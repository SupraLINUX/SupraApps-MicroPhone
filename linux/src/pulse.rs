//! Cliente mínimo de PulseAudio / pipewire-pulse vía `libpulse.so.0` (cargada con dlopen).
//!
//! Solo se usa para cargar/descargar módulos (el micrófono virtual) y listar los existentes.
//! El audio en sí viaja por el FIFO que atiende `module-pipe-source`.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::sync::Arc;
use std::time::{Duration, Instant};

use libloading::Library;

#[repr(C)]
struct PaMainloop {
    _private: [u8; 0],
}
#[repr(C)]
struct PaMainloopApi {
    _private: [u8; 0],
}
#[repr(C)]
struct PaContext {
    _private: [u8; 0],
}
#[repr(C)]
struct PaOperation {
    _private: [u8; 0],
}

#[repr(C)]
struct PaModuleInfo {
    index: u32,
    name: *const c_char,
    argument: *const c_char,
    n_used: u32,
    auto_unload: c_int,
    proplist: *mut c_void,
}

type MainloopNew = unsafe extern "C" fn() -> *mut PaMainloop;
type MainloopGetApi = unsafe extern "C" fn(*mut PaMainloop) -> *mut PaMainloopApi;
type MainloopFree = unsafe extern "C" fn(*mut PaMainloop);
type MainloopIterate = unsafe extern "C" fn(*mut PaMainloop, c_int, *mut c_int) -> c_int;
type ContextNew = unsafe extern "C" fn(*mut PaMainloopApi, *const c_char) -> *mut PaContext;
type ContextConnect = unsafe extern "C" fn(*mut PaContext, *const c_char, c_int, *const c_void) -> c_int;
type ContextDisconnect = unsafe extern "C" fn(*mut PaContext);
type ContextUnref = unsafe extern "C" fn(*mut PaContext);
type ContextGetState = unsafe extern "C" fn(*const PaContext) -> c_int;
type ContextLoadModule = unsafe extern "C" fn(
    *mut PaContext,
    *const c_char,
    *const c_char,
    Option<unsafe extern "C" fn(*mut PaContext, u32, *mut c_void)>,
    *mut c_void,
) -> *mut PaOperation;
type ContextUnloadModule = unsafe extern "C" fn(
    *mut PaContext,
    u32,
    Option<unsafe extern "C" fn(*mut PaContext, c_int, *mut c_void)>,
    *mut c_void,
) -> *mut PaOperation;
type ContextGetModuleInfoList = unsafe extern "C" fn(
    *mut PaContext,
    Option<unsafe extern "C" fn(*mut PaContext, *const PaModuleInfo, c_int, *mut c_void)>,
    *mut c_void,
) -> *mut PaOperation;
type OperationUnref = unsafe extern "C" fn(*mut PaOperation);

const PA_CONTEXT_READY: c_int = 4;
const PA_CONTEXT_FAILED: c_int = 5;
const PA_CONTEXT_TERMINATED: c_int = 6;

/// Funciones de libpulse cargadas dinámicamente.
pub struct PulseApi {
    _lib: Library,
    mainloop_new: MainloopNew,
    mainloop_get_api: MainloopGetApi,
    mainloop_free: MainloopFree,
    mainloop_iterate: MainloopIterate,
    context_new: ContextNew,
    context_connect: ContextConnect,
    context_disconnect: ContextDisconnect,
    context_unref: ContextUnref,
    context_get_state: ContextGetState,
    context_load_module: ContextLoadModule,
    context_unload_module: ContextUnloadModule,
    context_get_module_info_list: ContextGetModuleInfoList,
    operation_unref: OperationUnref,
}

impl PulseApi {
    pub fn load() -> Result<Arc<Self>, String> {
        let lib = unsafe {
            Library::new("libpulse.so.0").or_else(|_| Library::new("libpulse.so"))
        }
        .map_err(|e| format!("No se pudo cargar libpulse (¿PipeWire/PulseAudio instalado?): {e}"))?;

        unsafe {
            macro_rules! sym {
                ($name:literal, $ty:ty) => {{
                    let s = lib
                        .get::<$ty>(concat!($name, "\0").as_bytes())
                        .map_err(|e| format!("libpulse no exporta {}: {e}", $name))?;
                    *s
                }};
            }
            Ok(Arc::new(Self {
                mainloop_new: sym!("pa_mainloop_new", MainloopNew),
                mainloop_get_api: sym!("pa_mainloop_get_api", MainloopGetApi),
                mainloop_free: sym!("pa_mainloop_free", MainloopFree),
                mainloop_iterate: sym!("pa_mainloop_iterate", MainloopIterate),
                context_new: sym!("pa_context_new", ContextNew),
                context_connect: sym!("pa_context_connect", ContextConnect),
                context_disconnect: sym!("pa_context_disconnect", ContextDisconnect),
                context_unref: sym!("pa_context_unref", ContextUnref),
                context_get_state: sym!("pa_context_get_state", ContextGetState),
                context_load_module: sym!("pa_context_load_module", ContextLoadModule),
                context_unload_module: sym!("pa_context_unload_module", ContextUnloadModule),
                context_get_module_info_list: sym!(
                    "pa_context_get_module_info_list",
                    ContextGetModuleInfoList
                ),
                operation_unref: sym!("pa_operation_unref", OperationUnref),
                _lib: lib,
            }))
        }
    }
}

#[derive(Debug, Clone)]
pub struct ModuleEntry {
    pub index: u32,
    pub name: String,
    pub argument: String,
}

struct RawSession {
    api: Arc<PulseApi>,
    mainloop: *mut PaMainloop,
    context: *mut PaContext,
}

// La sesión se usa desde un único hilo a la vez; los punteros son de PulseAudio.
unsafe impl Send for RawSession {}

impl Drop for RawSession {
    fn drop(&mut self) {
        unsafe {
            (self.api.context_disconnect)(self.context);
            (self.api.context_unref)(self.context);
            (self.api.mainloop_free)(self.mainloop);
        }
    }
}

impl RawSession {
    fn pump_until(&self, timeout: Duration, mut done: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if done() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            unsafe {
                (self.api.mainloop_iterate)(self.mainloop, 0, std::ptr::null_mut());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Sesión PulseAudio conectada (al servidor por defecto del usuario).
pub struct PulseSession {
    raw: RawSession,
}

impl PulseSession {
    pub fn connect(api: Arc<PulseApi>, client_name: &str) -> Result<Self, String> {
        unsafe {
            let mainloop = (api.mainloop_new)();
            if mainloop.is_null() {
                return Err("pa_mainloop_new falló".into());
            }
            let ml_api = (api.mainloop_get_api)(mainloop);
            let name = CString::new(client_name).unwrap_or_else(|_| CString::new("MicroPhone").unwrap());
            let context = (api.context_new)(ml_api, name.as_ptr());
            if context.is_null() {
                (api.mainloop_free)(mainloop);
                return Err("pa_context_new falló".into());
            }
            let raw = RawSession {
                api: api.clone(),
                mainloop,
                context,
            };
            let rc = (raw.api.context_connect)(raw.context, std::ptr::null(), 0, std::ptr::null());
            if rc < 0 {
                return Err("No se pudo conectar al servidor de audio (PipeWire/PulseAudio)".into());
            }
            let mut last_state = 0;
            let ok = raw.pump_until(Duration::from_secs(5), || {
                last_state = (raw.api.context_get_state)(raw.context);
                last_state >= PA_CONTEXT_READY
            });
            if !ok {
                return Err("Tiempo agotado conectando al servidor de audio".into());
            }
            if last_state == PA_CONTEXT_FAILED || last_state == PA_CONTEXT_TERMINATED {
                return Err(format!(
                    "El servidor de audio rechazó la conexión (estado {last_state})"
                ));
            }
            if last_state != PA_CONTEXT_READY {
                return Err("La conexión con el servidor de audio no quedó lista".into());
            }
            Ok(Self { raw })
        }
    }

    pub fn load_module(&self, name: &str, args: &str) -> Result<u32, String> {
        let c_name = CString::new(name).map_err(|_| "nombre de módulo inválido".to_string())?;
        let c_args = CString::new(args).map_err(|_| "argumentos de módulo inválidos".to_string())?;

        unsafe extern "C" fn cb(_c: *mut PaContext, idx: u32, ud: *mut c_void) {
            let slot = ud as *mut Option<u32>;
            *slot = Some(idx);
        }

        let mut slot: Box<Option<u32>> = Box::new(None);
        let slot_ptr: *mut Option<u32> = &mut *slot;
        let op = unsafe {
            (self.raw.api.context_load_module)(
                self.raw.context,
                c_name.as_ptr(),
                c_args.as_ptr(),
                Some(cb),
                slot_ptr as *mut c_void,
            )
        };
        if op.is_null() {
            return Err("pa_context_load_module devolvió un puntero nulo".into());
        }
        let done = self.raw.pump_until(Duration::from_secs(5), || {
            unsafe { (*slot_ptr).is_some() }
        });
        unsafe { (self.raw.api.operation_unref)(op) };
        if done {
            let idx = unsafe { *slot_ptr };
            match idx {
                Some(i) => Ok(i),
                None => Err(format!("No se pudo cargar el módulo {name}")),
            }
        } else {
            // El callback podría ejecutarse más tarde; evitamos liberar la memoria.
            std::mem::forget(slot);
            Err(format!("Tiempo agotado cargando el módulo {name}"))
        }
    }

    pub fn unload_module(&self, index: u32) -> Result<(), String> {
        unsafe extern "C" fn cb(_c: *mut PaContext, success: c_int, ud: *mut c_void) {
            let slot = ud as *mut Option<bool>;
            *slot = Some(success != 0);
        }

        let mut slot: Box<Option<bool>> = Box::new(None);
        let slot_ptr: *mut Option<bool> = &mut *slot;
        let op = unsafe {
            (self.raw.api.context_unload_module)(
                self.raw.context,
                index,
                Some(cb),
                slot_ptr as *mut c_void,
            )
        };
        if op.is_null() {
            return Err("pa_context_unload_module devolvió un puntero nulo".into());
        }
        let done = self
            .raw
            .pump_until(Duration::from_secs(3), || unsafe { (*slot_ptr).is_some() });
        unsafe { (self.raw.api.operation_unref)(op) };
        if done {
            match unsafe { *slot_ptr } {
                Some(true) => Ok(()),
                _ => Err("El servidor de audio no pudo descargar el módulo".into()),
            }
        } else {
            std::mem::forget(slot);
            Err("Tiempo agotado descargando el módulo".into())
        }
    }

    pub fn list_modules(&self) -> Result<Vec<ModuleEntry>, String> {
        struct ListState {
            entries: Vec<ModuleEntry>,
            done: bool,
        }

        unsafe extern "C" fn cb(
            _c: *mut PaContext,
            info: *const PaModuleInfo,
            eol: c_int,
            ud: *mut c_void,
        ) {
            let state = &mut *(ud as *mut ListState);
            if eol != 0 {
                state.done = true;
                return;
            }
            if info.is_null() {
                return;
            }
            let info = &*info;
            let read_str = |p: *const c_char| -> String {
                if p.is_null() {
                    String::new()
                } else {
                    CStr::from_ptr(p).to_string_lossy().into_owned()
                }
            };
            state.entries.push(ModuleEntry {
                index: info.index,
                name: read_str(info.name),
                argument: read_str(info.argument),
            });
        }

        let mut state = Box::new(ListState {
            entries: Vec::new(),
            done: false,
        });
        let state_ptr: *mut ListState = &mut *state;
        let op = unsafe {
            (self.raw.api.context_get_module_info_list)(
                self.raw.context,
                Some(cb),
                state_ptr as *mut c_void,
            )
        };
        if op.is_null() {
            return Err("pa_context_get_module_info_list devolvió un puntero nulo".into());
        }
        let done = self
            .raw
            .pump_until(Duration::from_secs(3), || unsafe { (*state_ptr).done });
        unsafe { (self.raw.api.operation_unref)(op) };
        if done {
            Ok(state.entries.clone())
        } else {
            Err("Tiempo agotado listando módulos".into())
        }
    }
}
