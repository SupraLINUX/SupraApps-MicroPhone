//! Estado compartido entre la UI y los hilos de red/audio.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

#[derive(Debug, Clone, PartialEq)]
pub enum VmStatus {
    Stopped,
    Starting,
    Running,
    Error(String),
}

#[derive(Debug, Clone)]
pub struct ClientInfo {
    pub device: String,
    /// IP:puerto de origen del cliente.
    pub addr: String,
    /// "udp" (Wi-Fi/LAN) o "tcp" (USB/adb reverse).
    pub transport: String,
    pub session: u32,
    pub connected_at: Instant,
    pub last_audio: Option<Instant>,
}

impl ClientInfo {
    pub fn transport_label(&self) -> &'static str {
        if self.transport == "tcp" {
            "USB / TCP"
        } else {
            "Wi-Fi / LAN"
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct AudioStats {
    pub rms: f32,
    /// Pico con retención (peak hold), 0..1 en amplitud lineal.
    pub peak: f32,
    pub received: u64,
    pub lost: u64,
    pub dropped: u64,
    pub underruns: u64,
    pub buffer_ms: u32,
    pub packets_ignored: u64,
}

pub struct AppState {
    pub hostname: String,
    pub ips: Vec<String>,
    pub port: u16,
    pub vm_status: VmStatus,
    pub client: Option<ClientInfo>,
    pub audio: AudioStats,
    /// Ganancia lineal aplicada a la señal (1.0 = 100 %).
    pub gain: f32,
    pub muted: bool,
    /// Al cerrar la ventana, seguir en segundo plano en la bandeja.
    pub minimize_to_tray: bool,
    /// Si hay una bandeja StatusNotifier disponible.
    pub tray_available: bool,
    /// Si el backend de ventanas permite ocultar/mostrar la ventana (X11/XWayland).
    pub hide_supported: bool,
}

impl AppState {
    pub fn new(hostname: String, ips: Vec<String>, port: u16) -> Self {
        Self {
            hostname,
            ips,
            port,
            vm_status: VmStatus::Stopped,
            client: None,
            audio: AudioStats::default(),
            gain: 1.0,
            muted: false,
            minimize_to_tray: true,
            tray_available: false,
            hide_supported: false,
        }
    }
}

pub type SharedState = Arc<Mutex<AppState>>;

/// Bloquea el estado ignorando envenenamientos del mutex.
pub fn lock(state: &SharedState) -> MutexGuard<'_, AppState> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}
