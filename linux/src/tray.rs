//! Icono y menú en la bandeja del sistema (StatusNotifierItem vía ksni).
//!
//! Funciona en KDE Plasma, XFCE, Cinnamon, GNOME (con extensión AppIndicator) y
//! cualquier entorno que implemente StatusNotifierWatcher.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use eframe::egui;
use ksni::blocking::{Handle, TrayMethods};

use crate::server::Server;
use crate::state::{lock, SharedState};

/// Banderas para comunicar pedidos del tray al bucle de la interfaz.
#[derive(Default)]
pub struct UiFlags {
    pub show_window: AtomicBool,
    pub quit_requested: AtomicBool,
}

struct Tray {
    state: SharedState,
    server: Option<Arc<Server>>,
    flags: Arc<UiFlags>,
    ctx: egui::Context,
    icon: ksni::Icon,
    muted: bool,
    connected: bool,
    device: String,
}

impl Tray {
    fn request_show(&self) {
        self.flags.show_window.store(true, Ordering::SeqCst);
        self.ctx.request_repaint();
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "microphone".into()
    }

    fn category(&self) -> ksni::Category {
        ksni::Category::Hardware
    }

    fn status(&self) -> ksni::Status {
        ksni::Status::Active
    }

    fn title(&self) -> String {
        "MicroPhone".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![self.icon.clone()]
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        let mut description = if self.connected {
            if self.device.is_empty() {
                "Transmitiendo audio".to_string()
            } else {
                format!("Transmitiendo desde {}", self.device)
            }
        } else {
            "Esperando teléfono".to_string()
        };
        if self.muted {
            description.push_str(" · silenciado");
        }
        ksni::ToolTip {
            icon_name: String::new(),
            icon_pixmap: vec![self.icon.clone()],
            title: "MicroPhone".into(),
            description,
        }
    }

    fn activate(&mut self, _x: i32, _y: i32, _token: Option<String>) {
        self.request_show();
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::*;
        vec![
            StandardItem {
                label: "Mostrar ventana".into(),
                activate: Box::new(|this: &mut Tray, _| this.request_show()),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Desconectar teléfono".into(),
                enabled: self.connected,
                activate: Box::new(|this: &mut Tray, _| {
                    if let Some(server) = &this.server {
                        server.disconnect_client();
                    }
                }),
                ..Default::default()
            }
            .into(),
            CheckmarkItem {
                label: "Silenciar micrófono".into(),
                checked: self.muted,
                activate: Box::new(|this: &mut Tray, _| {
                    let muted = !this.muted;
                    this.muted = muted;
                    lock(&this.state).muted = muted;
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Salir".into(),
                activate: Box::new(|this: &mut Tray, _| {
                    this.flags.quit_requested.store(true, Ordering::SeqCst);
                    this.ctx.request_repaint();
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

pub struct TrayHandle {
    _handle: Handle<Tray>,
}

/// Intenta publicar el icono en la bandeja. Devuelve None si el entorno no la soporta.
pub fn spawn(
    state: SharedState,
    server: Option<Arc<Server>>,
    flags: Arc<UiFlags>,
    ctx: egui::Context,
) -> Option<TrayHandle> {
    let Some(icon) = load_icon() else {
        eprintln!("[microphone] aviso: no se pudo cargar el icono de bandeja");
        return None;
    };
    let (muted, connected, device) = snapshot(&state);

    let tray = Tray {
        state: state.clone(),
        server,
        flags,
        ctx,
        icon,
        muted,
        connected,
        device,
    };
    let handle = match tray.spawn() {
        Ok(h) => h,
        Err(e) => {
            eprintln!("[microphone] aviso: bandeja del sistema no disponible: {e}");
            return None;
        }
    };

    // Mantiene sincronizado el menú del tray con los cambios hechos desde la ventana.
    let h2 = handle.clone();
    let state2 = state;
    let _ = thread::Builder::new()
        .name("microphone-tray".into())
        .spawn(move || {
            let mut last = snapshot(&state2);
            loop {
                thread::sleep(Duration::from_millis(400));
                if h2.is_stopped() {
                    break;
                }
                let current = snapshot(&state2);
                if current != last {
                    last = current.clone();
                    let (muted, connected, device) = current;
                    let res = h2.update(move |tray: &mut Tray| {
                        tray.muted = muted;
                        tray.connected = connected;
                        tray.device = device;
                    });
                    if res.is_none() {
                        break;
                    }
                }
            }
        });

    Some(TrayHandle { _handle: handle })
}

fn snapshot(state: &SharedState) -> (bool, bool, String) {
    let st = lock(state);
    (
        st.muted,
        st.client.is_some(),
        st.client
            .as_ref()
            .map(|c| c.device.clone())
            .unwrap_or_default(),
    )
}

fn load_icon() -> Option<ksni::Icon> {
    let data = include_bytes!("../assets/icon-64.png");
    let decoder = png::Decoder::new(std::io::Cursor::new(&data[..]));
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let bytes = &buf[..info.buffer_size()];
    let mut argb: Vec<u8> = Vec::with_capacity((info.width * info.height * 4) as usize);
    match info.color_type {
        png::ColorType::Rgba => {
            for px in bytes.chunks_exact(4) {
                argb.extend_from_slice(&[px[3], px[0], px[1], px[2]]);
            }
        }
        png::ColorType::Rgb => {
            for px in bytes.chunks_exact(3) {
                argb.extend_from_slice(&[255, px[0], px[1], px[2]]);
            }
        }
        _ => return None,
    }
    Some(ksni::Icon {
        width: info.width as i32,
        height: info.height as i32,
        data: argb,
    })
}
