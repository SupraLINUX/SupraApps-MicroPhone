mod app;
mod audio;
mod desktop_install;
mod discovery;
mod jitter;
mod protocol;
mod pulse;
mod server;
mod state;
mod theme;
mod tray;
mod virtual_mic;

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use audio::AudioCmd;
use protocol::DEFAULT_PORT;
use state::{AppState, SharedState};
use virtual_mic::{fifo_path, start_vm, VirtualMic};

const HELP: &str = "\
MicroPhone — micrófono inalámbrico para Linux

USO:
    microphone [OPCIONES]

OPCIONES:
    -p, --port <PUERTO>   Puerto TCP/UDP de escucha (por defecto 47800)
        --headless        No abre la interfaz gráfica (modo servidor)
        --install         Instala el acceso en el menú de aplicaciones con su ícono
                          (copia el AppImage a ~/.local/bin y usa el id com.microphone.app)
        --uninstall       Quita el acceso del menú y los íconos instalados
    -h, --help            Muestra esta ayuda
    -V, --version         Muestra la versión
";

fn main() {
    let mut port = DEFAULT_PORT;
    let mut headless = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--port" | "-p" => {
                let Some(value) = args.next() else {
                    eprintln!("Falta el valor de --port\n\n{HELP}");
                    std::process::exit(2);
                };
                match value.parse::<u16>() {
                    Ok(p) if p > 0 => port = p,
                    _ => {
                        eprintln!("Puerto inválido: {value}");
                        std::process::exit(2);
                    }
                }
            }
            "--headless" => headless = true,
            "--install" => {
                if let Err(e) = desktop_install::install() {
                    eprintln!("[microphone] {e}");
                    std::process::exit(1);
                }
                return;
            }
            "--uninstall" => {
                if let Err(e) = desktop_install::uninstall() {
                    eprintln!("[microphone] {e}");
                    std::process::exit(1);
                }
                return;
            }
            "--help" | "-h" => {
                println!("{HELP}");
                return;
            }
            "--version" | "-V" => {
                println!("MicroPhone {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            other => {
                eprintln!("Argumento desconocido: {other}\n\n{HELP}");
                std::process::exit(2);
            }
        }
    }

    let hostname = hostname();
    let ips = local_ips();
    let state: SharedState = Arc::new(Mutex::new(AppState::new(hostname.clone(), ips.clone(), port)));

    let fifo = fifo_path();
    let (tx, rx) = mpsc::channel::<AudioCmd>();
    let _audio_thread = audio::spawn_audio_thread(state.clone(), rx, fifo.clone());

    // Instancia única: si el puerto ya está ocupado (otra instancia abierta), salir
    // antes de cargar el micrófono virtual o anunciarse por mDNS.
    let server = match server::Server::start(port, state.clone(), tx.clone()) {
        Ok(s) => Arc::new(s),
        Err(e) => {
            let msg = format!(
                "No se pudo iniciar MicroPhone: {e}.\nProbablemente ya haya otra instancia abierta (revisá la ventana o la bandeja del sistema)."
            );
            eprintln!("[microphone] {msg}");
            if !headless {
                show_launch_error(&msg);
            }
            std::process::exit(1);
        }
    };

    let api_result = pulse::PulseApi::load();
    let mut vm = VirtualMic::new(api_result, fifo);
    start_vm(&mut vm, &state);
    if let state::VmStatus::Error(e) = state::lock(&state).vm_status.clone() {
        eprintln!("[microphone] micrófono virtual: {e}");
        if headless {
            std::process::exit(1);
        }
    }

    let discovery = match discovery::Discovery::start(port, &hostname, &ips) {
        Ok(d) => Some(d),
        Err(e) => {
            eprintln!("[microphone] aviso: descubrimiento mDNS no disponible: {e}");
            None
        }
    };

    if headless {
        eprintln!(
            "[microphone] escuchando en TCP/UDP {port} como «{hostname}» ({})",
            if ips.is_empty() {
                "sin IP detectada".to_string()
            } else {
                ips.join(", ")
            }
        );
        loop {
            thread::sleep(Duration::from_secs(3600));
        }
    }

    let state_for_app = state.clone();
    let flags = Arc::new(tray::UiFlags::default());
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_inner_size([500.0, 720.0])
        .with_min_inner_size([440.0, 560.0])
        .with_app_id("com.microphone.app")
        .with_title("MicroPhone");
    if let Some(icon) = load_icon() {
        viewport = viewport.with_icon(icon);
    }
    let mut native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    // En Wayland winit no puede ocultar/mostrar ventanas (set_visible es no-op), así que
    // si hay XWayland (variable DISPLAY) usamos el backend X11 para que "cerrar a la
    // bandeja" funcione de verdad y la ventana se pueda restaurar desde el icono.
    let use_x11 = std::env::var_os("DISPLAY").is_some();
    let hide_supported = use_x11;
    if use_x11 {
        native_options.event_loop_builder = Some(Box::new(|builder| {
            use winit::platform::x11::EventLoopBuilderExtX11;
            builder.with_x11();
        }));
    }
    let result = eframe::run_native(
        "MicroPhone",
        native_options,
        Box::new(move |cc| {
            Ok(Box::new(app::MicroPhoneApp::new(
                cc,
                state_for_app,
                server,
                vm,
                flags,
                hide_supported,
                discovery,
            )))
        }),
    );
    if let Err(e) = result {
        eprintln!("[microphone] error de interfaz gráfica: {e}");
    }
    let _ = tx.send(AudioCmd::Shutdown);
}

/// Muestra un aviso al usuario cuando la app no puede arrancar (p. ej. ya hay otra instancia).
fn show_launch_error(message: &str) {
    use std::process::{Command, Stdio};

    if Command::new("notify-send")
        .args(["-a", "MicroPhone", "-u", "critical", "MicroPhone", message])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
    {
        return;
    }
    let text_arg = format!("--text={message}");
    if Command::new("zenity")
        .args(["--error", "--title=MicroPhone", "--width=420", &text_arg])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
    {
        return;
    }
}

fn hostname() -> String {
    let mut buf = [0 as libc::c_char; 256];
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr(), buf.len()) };
    if rc == 0 {
        let bytes: Vec<u8> = buf
            .iter()
            .take_while(|&&c| c != 0)
            .map(|&c| c as u8)
            .collect();
        let s = String::from_utf8_lossy(&bytes).trim().to_string();
        if !s.is_empty() {
            return s;
        }
    }
    std::env::var("HOSTNAME").unwrap_or_else(|_| "linux".into())
}

fn is_virtual_iface(name: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "docker", "br-", "veth", "virbr", "podman", "cni", "flannel", "kube", "lxc", "lxd", "vmnet",
        "vboxnet", "zt", "tailscale",
    ];
    PREFIXES.iter().any(|p| name.starts_with(p))
}

fn local_ips() -> Vec<String> {
    let mut list: Vec<(u8, String)> = Vec::new();
    if let Ok(ifaces) = if_addrs::get_if_addrs() {
        for iface in ifaces {
            if iface.is_loopback() || is_virtual_iface(&iface.name) {
                continue;
            }
            if let std::net::IpAddr::V4(v4) = iface.ip() {
                if v4.is_link_local() || v4.is_loopback() || v4.is_unspecified() {
                    continue;
                }
                let prio = if v4.is_private() { 0 } else { 1 };
                list.push((prio, v4.to_string()));
            }
        }
    }
    list.sort();
    list.dedup_by(|a, b| a.1 == b.1);
    list.into_iter().map(|(_, s)| s).collect()
}

fn load_icon() -> Option<std::sync::Arc<eframe::egui::IconData>> {
    // 128x128: un PNG de 256x256 genera un pedido X11 (_NET_WM_ICON) demasiado
    // grande que XWayland descarta en silencio y la ventana queda sin icono.
    let data = include_bytes!("../assets/icon-128.png");
    let decoder = png::Decoder::new(std::io::Cursor::new(&data[..]));
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let bytes = &buf[..info.buffer_size()];
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => bytes
            .chunks_exact(3)
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        _ => return None,
    };
    Some(std::sync::Arc::new(eframe::egui::IconData {
        rgba,
        width: info.width,
        height: info.height,
    }))
}

