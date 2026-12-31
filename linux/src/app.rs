//! Interfaz gráfica (egui/eframe).

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use eframe::egui;
use egui::Color32;

use crate::server::Server;
use crate::state::{lock, AudioStats, ClientInfo, SharedState, VmStatus};
use crate::tray::{self, TrayHandle, UiFlags};
use crate::virtual_mic::{start_vm, VirtualMic};

const BG: Color32 = Color32::from_rgb(16, 18, 23);
const CARD: Color32 = Color32::from_rgb(27, 30, 38);
const BORDER: Color32 = Color32::from_rgb(45, 50, 62);
const TEXT: Color32 = Color32::from_rgb(232, 235, 242);
const MUTED: Color32 = Color32::from_rgb(145, 153, 170);
const ACCENT: Color32 = Color32::from_rgb(52, 199, 163);
const AMBER: Color32 = Color32::from_rgb(245, 180, 70);
const RED: Color32 = Color32::from_rgb(240, 105, 105);

pub struct MicroPhoneApp {
    state: SharedState,
    server: Option<Arc<Server>>,
    vm: VirtualMic,
    flags: Arc<UiFlags>,
    _tray: Option<TrayHandle>,
}

struct Snapshot {
    hostname: String,
    ips: Vec<String>,
    port: u16,
    vm_status: VmStatus,
    server_error: Option<String>,
    client: Option<ClientInfo>,
    audio: AudioStats,
    gain: f32,
    muted: bool,
    minimize_to_tray: bool,
    tray_available: bool,
    hide_supported: bool,
}

impl MicroPhoneApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        state: SharedState,
        server: Option<Arc<Server>>,
        vm: VirtualMic,
        flags: Arc<UiFlags>,
        hide_supported: bool,
    ) -> Self {
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = BG;
        visuals.window_fill = BG;
        visuals.override_text_color = Some(TEXT);
        visuals.widgets.noninteractive.bg_fill = CARD;
        visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, BORDER);
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(40, 44, 56);
        visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(40, 44, 56);
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(52, 58, 74);
        visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(52, 58, 74);
        visuals.widgets.active.bg_fill = Color32::from_rgb(60, 68, 86);
        visuals.selection.bg_fill = Color32::from_rgb(36, 120, 104);
        visuals.selection.stroke = egui::Stroke::new(1.0, ACCENT);
        cc.egui_ctx.set_visuals(visuals);

        let tray = tray::spawn(
            state.clone(),
            server.clone(),
            flags.clone(),
            cc.egui_ctx.clone(),
        );
        let tray_available = tray.is_some();
        {
            let mut st = lock(&state);
            st.tray_available = tray_available;
            st.hide_supported = hide_supported;
            if !tray_available || !hide_supported {
                st.minimize_to_tray = false;
            }
        }
        Self {
            state,
            server,
            vm,
            flags,
            _tray: tray,
        }
    }

    fn snapshot(&self) -> Snapshot {
        let st = lock(&self.state);
        Snapshot {
            hostname: st.hostname.clone(),
            ips: st.ips.clone(),
            port: st.port,
            vm_status: st.vm_status.clone(),
            server_error: st.server_error.clone(),
            client: st.client.clone(),
            audio: st.audio.clone(),
            gain: st.gain,
            muted: st.muted,
            minimize_to_tray: st.minimize_to_tray,
            tray_available: st.tray_available,
            hide_supported: st.hide_supported,
        }
    }
}

impl eframe::App for MicroPhoneApp {
    /// Se ejecuta también con la ventana oculta (minimizada a la bandeja).
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.flags.quit_requested.swap(false, Ordering::SeqCst) {
            // Descarga el micrófono virtual y sale de forma ordenada.
            self.vm.stop();
            std::process::exit(0);
        }
        if self.flags.show_window.swap(false, Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            ctx.request_repaint();
        }
    }

    fn ui(&mut self, root_ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let snap = self.snapshot();
        let mut gain = snap.gain;
        let mut muted = snap.muted;
        let mut minimize_to_tray = snap.minimize_to_tray;
        let mut disconnect = false;
        let mut retry_vm = false;

        // Cerrar la ventana: si está activada la bandeja, ocultar en vez de salir.
        if root_ui.input(|i| i.viewport().close_requested())
            && minimize_to_tray
            && snap.tray_available
            && snap.hide_supported
        {
            root_ui
                .ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
            root_ui
                .ctx()
                .send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BG)
                    .inner_margin(egui::Margin::same(18)),
            )
            .show(root_ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("MicroPhone")
                            .size(26.0)
                            .strong()
                            .color(TEXT),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                                .size(12.0)
                                .color(MUTED),
                        );
                    });
                });
                ui.label(
                    egui::RichText::new("Micrófono inalámbrico para Linux")
                        .size(13.0)
                        .color(MUTED),
                );
                ui.add_space(14.0);

                // ----- Estado -----
                card(ui, |ui| {
                    section_title(ui, "ESTADO");
                    if let Some(err) = &snap.server_error {
                        status_line(ui, RED, "Servidor no disponible", err);
                    } else {
                        status_line(ui, ACCENT, "Servidor activo", &format!("Puerto TCP/UDP {}", snap.port));
                    }
                    ui.add_space(6.0);
                    match &snap.vm_status {
                        VmStatus::Running => {
                            status_line(
                                ui,
                                ACCENT,
                                "Micrófono virtual activo",
                                "Elegí «MicroPhone» como entrada en tus apps (Discord, OBS, navegador…).",
                            );
                        }
                        VmStatus::Starting | VmStatus::Stopped => {
                            status_line(ui, AMBER, "Micrófono virtual iniciándose…", "");
                        }
                        VmStatus::Error(msg) => {
                            status_line(ui, RED, "Micrófono virtual inactivo", msg);
                            ui.add_space(4.0);
                            if ui.button("Reintentar").clicked() {
                                retry_vm = true;
                            }
                        }
                    }
                });

                ui.add_space(10.0);

                // ----- Conexión -----
                card(ui, |ui| {
                    section_title(ui, "CONEXIÓN");
                    match &snap.client {
                        Some(c) => {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(&c.device).size(17.0).strong());
                                ui.label(
                                    egui::RichText::new(format!("· {}", c.transport_label()))
                                        .size(12.0)
                                        .color(MUTED),
                                );
                            });
                            ui.label(
                                egui::RichText::new(format!("{} · conectado hace {}", c.addr, fmt_elapsed(c.connected_at.elapsed())))
                                    .size(12.0)
                                    .color(MUTED),
                            );
                            ui.add_space(4.0);
                            let audio_on = c
                                .last_audio
                                .map(|t| t.elapsed() < Duration::from_millis(1500))
                                .unwrap_or(false);
                            ui.horizontal(|ui| {
                                ui.add_space(2.0);
                                dot(ui, if audio_on { ACCENT } else { AMBER }, 4.0);
                                ui.label(
                                    egui::RichText::new(if audio_on {
                                        "Audio activo"
                                    } else {
                                        "Sin audio (¿micrófono silenciado?)"
                                    })
                                    .size(12.5)
                                    .color(if audio_on { ACCENT } else { AMBER }),
                                );
                            });
                            ui.add_space(8.0);
                            if ui.button("Desconectar").clicked() {
                                disconnect = true;
                            }
                        }
                        None => {
                            ui.horizontal(|ui| {
                                ui.add_space(2.0);
                                dot(ui, MUTED, 5.0);
                                ui.label(egui::RichText::new("Esperando teléfono…").size(15.0).strong());
                            });
                            ui.label(
                                egui::RichText::new(
                                    "Abrí la app de Android y tocá este equipo en la lista para conectar.",
                                )
                                .size(12.5)
                                .color(MUTED),
                            );
                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(6.0);
                            ui.label(egui::RichText::new("Este equipo").size(11.0).color(MUTED));
                            ui.label(egui::RichText::new(format!("{} · puerto {}", snap.hostname, snap.port)).size(13.0));
                            if snap.ips.is_empty() {
                                ui.label(egui::RichText::new("Sin direcciones de red detectadas").size(12.0).color(AMBER));
                            } else {
                                for ip in &snap.ips {
                                    ui.label(
                                        egui::RichText::new(format!("{ip}:{}", snap.port))
                                            .size(13.0)
                                            .monospace(),
                                    );
                                }
                            }
                        }
                    }
                });

                ui.add_space(10.0);

                // ----- Audio -----
                card(ui, |ui| {
                    section_title(ui, "AUDIO");
                    let level = (snap.audio.rms * 3.0).sqrt().clamp(0.0, 1.0);
                    let meter_color = if muted || snap.client.is_none() {
                        MUTED
                    } else if level > 0.85 {
                        AMBER
                    } else {
                        ACCENT
                    };
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Nivel de entrada").size(12.0).color(MUTED));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new(format!("{:.0} %", level * 100.0))
                                    .size(12.0)
                                    .color(MUTED),
                            );
                        });
                    });
                    ui.add(
                        egui::ProgressBar::new(level)
                            .fill(meter_color)
                            .desired_width(f32::INFINITY),
                    );
                    ui.add_space(8.0);
                    let mut gain_pct = (gain * 100.0).round();
                    ui.add(
                        egui::Slider::new(&mut gain_pct, 0.0..=200.0)
                            .text("Ganancia")
                            .suffix(" %")
                            .step_by(1.0),
                    );
                    gain = (gain_pct / 100.0) as f32;
                    ui.checkbox(&mut muted, "Silenciar salida");
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        stat_chip(ui, "Recibidos", &format!("{}", snap.audio.received), TEXT);
                        stat_chip(
                            ui,
                            "Perdidos",
                            &format!("{}", snap.audio.lost),
                            if snap.audio.lost > 0 { AMBER } else { MUTED },
                        );
                        stat_chip(
                            ui,
                            "Descartados",
                            &format!("{}", snap.audio.dropped),
                            if snap.audio.dropped > 0 { AMBER } else { MUTED },
                        );
                        stat_chip(ui, "Búfer", &format!("{} ms", snap.audio.buffer_ms), MUTED);
                    });
                });

                ui.add_space(10.0);

                // ----- Preferencias -----
                card(ui, |ui| {
                    section_title(ui, "PREFERENCIAS");
                    ui.add_enabled(
                        snap.tray_available && snap.hide_supported,
                        egui::Checkbox::new(
                            &mut minimize_to_tray,
                            "Mantener abierto en la bandeja al cerrar la ventana",
                        ),
                    );
                    if !snap.tray_available {
                        ui.label(
                            egui::RichText::new(
                                "La bandeja del sistema no está disponible en este entorno.",
                            )
                            .size(11.0)
                            .color(AMBER),
                        );
                    } else if !snap.hide_supported {
                        ui.label(
                            egui::RichText::new(
                                "Este entorno Wayland no permite ocultar la ventana; cerrarla cierra la app.",
                            )
                            .size(11.0)
                            .color(MUTED),
                        );
                    }
                });

            });

        {
            let mut st = lock(&self.state);
            st.gain = gain.clamp(0.0, 2.0);
            st.muted = muted;
            st.minimize_to_tray = minimize_to_tray;
        }
        if disconnect {
            if let Some(server) = &self.server {
                server.disconnect_client();
            }
        }
        if retry_vm {
            start_vm(&mut self.vm, &self.state);
        }
        root_ui
            .ctx()
            .request_repaint_after(Duration::from_millis(80));
    }
}

fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(CARD)
        .corner_radius(12)
        .inner_margin(egui::Margin::same(14))
        .stroke(egui::Stroke::new(1.0, BORDER))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

fn section_title(ui: &mut egui::Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .size(10.5)
            .strong()
            .color(MUTED),
    );
    ui.add_space(6.0);
}

fn dot(ui: &mut egui::Ui, color: Color32, radius: f32) {
    let size = radius * 2.0 + 4.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), radius, color);
}

fn status_line(ui: &mut egui::Ui, color: Color32, title: &str, detail: &str) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.add_space(5.0);
            dot(ui, color, 5.0);
        });
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(title).size(14.0).strong().color(TEXT));
            if !detail.is_empty() {
                ui.label(egui::RichText::new(detail).size(12.0).color(MUTED));
            }
        });
    });
}

fn stat_chip(ui: &mut egui::Ui, label: &str, value: &str, color: Color32) {
    ui.vertical(|ui| {
        ui.label(egui::RichText::new(value).size(15.0).strong().color(color));
        ui.label(egui::RichText::new(label).size(10.5).color(MUTED));
    });
    ui.add_space(14.0);
}

fn fmt_elapsed(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}
