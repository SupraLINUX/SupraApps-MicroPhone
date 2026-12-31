//! Micrófono virtual usando `module-pipe-source` de PipeWire-Pulse / PulseAudio.
//!
//! Se crea un FIFO y se carga el módulo apuntando a él. El hilo de audio escribe
//! frames PCM s16le mono 48 kHz al FIFO y el servidor de audio los expone como la
//! fuente "MicroPhone". Al salir se descarga el módulo y se borra el FIFO; si una
//! ejecución anterior quedó colgada, al arrancar se limpian los módulos huérfanos.

use std::ffi::CString;
use std::fs;
use std::io;
use std::os::fd::RawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::Arc;

use crate::pulse::{PulseApi, PulseSession};
use crate::state::{lock, SharedState, VmStatus};

pub const SOURCE_NAME: &str = "MicroPhone";
const PIPE_SOURCE_MODULE: &str = "module-pipe-source";

pub struct VirtualMic {
    api: Option<Arc<PulseApi>>,
    api_error: Option<String>,
    fifo_path: PathBuf,
    session: Option<PulseSession>,
    module_index: Option<u32>,
}

impl VirtualMic {
    pub fn new(api_result: Result<Arc<PulseApi>, String>, fifo_path: PathBuf) -> Self {
        let (api, api_error) = match api_result {
            Ok(api) => (Some(api), None),
            Err(e) => (None, Some(e)),
        };
        Self {
            api,
            api_error,
            fifo_path,
            session: None,
            module_index: None,
        }
    }

    /// Crea el FIFO y carga el módulo. Es idempotente si ya está activo.
    pub fn start(&mut self) -> Result<(), String> {
        if self.fifo_path.as_os_str().is_empty() {
            return Err("Ruta de FIFO inválida".into());
        }
        let api = self
            .api
            .clone()
            .ok_or_else(|| self.api_error.clone().unwrap_or_else(|| "libpulse no disponible".into()))?;
        self.ensure_fifo()?;

        let session = PulseSession::connect(api, "MicroPhone")?;
        let fifo_key = self
            .fifo_path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();

        // Limpiar módulos huérfanos de ejecuciones anteriores que apunten a nuestro FIFO.
        match session.list_modules() {
            Ok(modules) => {
                for m in modules {
                    if m.name == PIPE_SOURCE_MODULE && m.argument.contains(&fifo_key) {
                        let _ = session.unload_module(m.index);
                    }
                }
            }
            Err(e) => {
                // No es fatal: seguimos intentando cargar el módulo.
                eprintln!("[microphone] aviso: no se pudieron listar módulos: {e}");
            }
        }

        let args = format!(
            "file={} source_name={} format=s16le rate=48000 channels=1 source_properties=\"device.description='{}'\"",
            self.fifo_path.display(),
            SOURCE_NAME,
            SOURCE_NAME
        );
        let index = match session.load_module(PIPE_SOURCE_MODULE, &args) {
            Ok(idx) => idx,
            Err(e) => return Err(format!("No se pudo crear el micrófono virtual: {e}")),
        };
        self.module_index = Some(index);
        self.session = Some(session);
        Ok(())
    }

    /// Descarga el módulo y elimina el FIFO.
    pub fn stop(&mut self) {
        if let Some(session) = self.session.take() {
            if let Some(idx) = self.module_index.take() {
                if let Err(e) = session.unload_module(idx) {
                    eprintln!("[microphone] aviso: no se pudo descargar el módulo {idx}: {e}");
                }
            }
        }
        self.module_index = None;
        if let Ok(meta) = fs::symlink_metadata(&self.fifo_path) {
            if meta.file_type().is_fifo() {
                let _ = fs::remove_file(&self.fifo_path);
            }
        }
    }

    fn ensure_fifo(&self) -> Result<(), String> {
        let path = &self.fifo_path;
        if let Ok(meta) = fs::symlink_metadata(path) {
            if meta.file_type().is_fifo() {
                let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
                return Ok(());
            }
            let _ = fs::remove_file(path);
        }
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let c_path = CString::new(path.as_os_str().as_bytes())
            .map_err(|_| "La ruta del FIFO contiene bytes nulos".to_string())?;
        let rc = unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) };
        if rc != 0 {
            return Err(format!(
                "No se pudo crear el FIFO {}: {}",
                path.display(),
                io::Error::last_os_error()
            ));
        }
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        Ok(())
    }
}

impl Drop for VirtualMic {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Intenta activar el micrófono virtual y refleja el resultado en el estado compartido.
pub fn start_vm(vm: &mut VirtualMic, state: &SharedState) {
    lock(state).vm_status = VmStatus::Starting;
    let res = vm.start();
    let mut st = lock(state);
    st.vm_status = match res {
        Ok(()) => VmStatus::Running,
        Err(e) => VmStatus::Error(e),
    };
}

/// Escritor no bloqueante del FIFO. Si no hay ningún consumidor leyendo, los
/// frames simplemente se descartan (EAGAIN/ENXIO) sin bloquear el hilo de audio.
pub struct FifoWriter {
    path: PathBuf,
    fd: RawFd,
}

impl FifoWriter {
    pub fn new(path: PathBuf) -> Self {
        Self { path, fd: -1 }
    }

    fn open(&mut self) -> bool {
        if let Ok(c_path) = CString::new(self.path.as_os_str().as_bytes()) {
            let fd = unsafe {
                libc::open(
                    c_path.as_ptr(),
                    libc::O_WRONLY | libc::O_NONBLOCK | libc::O_CLOEXEC,
                )
            };
            if fd >= 0 {
                self.fd = fd;
                return true;
            }
        }
        false
    }

    fn close(&mut self) {
        if self.fd >= 0 {
            unsafe { libc::close(self.fd) };
            self.fd = -1;
        }
    }

    /// Intenta escribir el frame completo. Devuelve true si se escribió.
    pub fn write_frame(&mut self, data: &[u8]) -> bool {
        if self.fd < 0 && !self.open() {
            return false;
        }
        loop {
            let n = unsafe {
                libc::write(self.fd, data.as_ptr() as *const libc::c_void, data.len())
            };
            if n == data.len() as isize {
                return true;
            }
            if n < 0 {
                let err = io::Error::last_os_error()
                    .raw_os_error()
                    .unwrap_or(0);
                if err == libc::EINTR {
                    continue;
                }
                if err == libc::EPIPE {
                    // El lector cerró el FIFO: reabrir en el próximo intento.
                    self.close();
                    return false;
                }
                if err == libc::EAGAIN || err == libc::ENXIO {
                    return false;
                }
                self.close();
                return false;
            }
            // Escritura parcial: no debería ocurrir (frame < PIPE_BUF), descartamos.
            return false;
        }
    }
}

impl Drop for FifoWriter {
    fn drop(&mut self) {
        self.close();
    }
}

/// Directorio de runtime del usuario para el FIFO.
pub fn fifo_path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    dir.join("microphone.fifo")
}
