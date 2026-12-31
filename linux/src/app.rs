//! Interfaz gráfica (egui/eframe) — rediseño 0.3: temas oscuro/claro siguiendo la
//! preferencia del sistema (XDG Desktop Portal) y selector Auto/Claro/Oscuro.

use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, Sense,
    Stroke, StrokeKind, Theme, Vec2,
};

use crate::discovery::Discovery;
use crate::server::Server;
use crate::state::{lock, AudioStats, ClientInfo, SharedState, VmStatus};
use crate::theme::{self, Palette, ThemeMode};
use crate::tray::{self, TrayHandle, UiFlags};
use crate::virtual_mic::{start_vm, VirtualMic};

// ----- Familias tipográficas (Inter, 4 pesos estáticos) -----
const F_REG: &str = "Inter";
const F_MED: &str = "Inter Medium";
const F_SEMI: &str = "Inter SemiBold";
const F_BOLD: &str = "Inter Bold";

const CONTENT_MAX_W: f32 = 520.0;
const PAGE_MARGIN_X: f32 = 20.0;

fn font(name: &'static str, size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(Arc::from(name)))
}
fn reg(size: f32) -> FontId {
    font(F_REG, size)
}
fn med(size: f32) -> FontId {
    font(F_MED, size)
}
fn semi(size: f32) -> FontId {
    font(F_SEMI, size)
}
fn rich(text: impl Into<String>, f: FontId, color: Color32) -> egui::RichText {
    egui::RichText::new(text).font(f).color(color)
}
/// Color con transparencia (se compone al dibujar sobre la superficie que corresponda).
fn alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let fallbacks: Vec<String> = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();

    let weights: [(&str, &[u8]); 4] = [
        (F_REG, include_bytes!("../assets/fonts/Inter-Regular.ttf")),
        (F_MED, include_bytes!("../assets/fonts/Inter-Medium.ttf")),
        (F_SEMI, include_bytes!("../assets/fonts/Inter-SemiBold.ttf")),
        (F_BOLD, include_bytes!("../assets/fonts/Inter-Bold.ttf")),
    ];
    for (name, bytes) in weights {
        fonts.font_data.insert(
            name.to_string(),
            Arc::new(egui::FontData::from_static(bytes)),
        );
        let mut family_fonts = vec![name.to_string()];
        for fb in &fallbacks {
            if fb != name {
                family_fonts.push(fb.clone());
            }
        }
        fonts
            .families
            .insert(FontFamily::Name(Arc::from(name)), family_fonts);
    }

    // Los widgets estándar (links, scroll, tooltips) usan Inter Regular por defecto.
    let mut proportional = vec![F_REG.to_string()];
    for fb in &fallbacks {
        if fb != F_REG {
            proportional.push(fb.clone());
        }
    }
    fonts.families.insert(FontFamily::Proportional, proportional);
    ctx.set_fonts(fonts);
}

fn setup_style(ctx: &egui::Context) {
    setup_fonts(ctx);
    for theme in [Theme::Dark, Theme::Light] {
        let pal = theme::palette(theme);
        let mut visuals = match theme {
            Theme::Dark => egui::Visuals::dark(),
            Theme::Light => egui::Visuals::light(),
        };
        visuals.panel_fill = pal.bg;
        visuals.window_fill = pal.bg;
        visuals.override_text_color = Some(pal.text);
        visuals.hyperlink_color = pal.accent;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, pal.border);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, pal.text);
        // La barra de scroll flotante de egui pinta el tirador con el `fg_stroke`
        // de los widgets inactivo/hover/activo: sin esto, en tema claro hereda el
        // gris casi negro del tema por defecto y se ve una barra negra.
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, pal.scroll_handle);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, pal.scroll_handle_hover);
        visuals.widgets.active.fg_stroke = Stroke::new(1.0, pal.scroll_handle_active);
        visuals.extreme_bg_color = pal.bg;
        visuals.selection.bg_fill = alpha(pal.accent, 70);
        visuals.selection.stroke = Stroke::new(1.0, pal.accent);

        let mut style = (*ctx.style_of(theme)).clone();
        style.visuals = visuals;
        style.spacing.scroll = egui::style::ScrollStyle::floating();
        style.spacing.scroll.bar_width = 8.0;
        style.spacing.item_spacing = Vec2::new(8.0, 8.0);
        style.spacing.button_padding = Vec2::new(10.0, 6.0);
        style
            .text_styles
            .insert(egui::TextStyle::Body, reg(13.5));
        style
            .text_styles
            .insert(egui::TextStyle::Button, med(13.5));
        style.text_styles.insert(egui::TextStyle::Small, reg(11.5));
        ctx.set_style_of(theme, style);
    }
}

pub struct MicroPhoneApp {
    state: SharedState,
    server: Arc<Server>,
    vm: VirtualMic,
    flags: Arc<UiFlags>,
    _tray: Option<TrayHandle>,
    discovery: Option<Discovery>,
    icon_tex: Option<egui::TextureHandle>,
    show_details: bool,
    show_help: bool,
    // Tema
    theme_mode: ThemeMode,
    system_theme: Theme,
    active_theme: Option<Theme>,
    theme_rx: Receiver<Theme>,
}

struct Snapshot {
    hostname: String,
    ips: Vec<String>,
    port: u16,
    vm_status: VmStatus,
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
        server: Arc<Server>,
        vm: VirtualMic,
        flags: Arc<UiFlags>,
        hide_supported: bool,
        discovery: Option<Discovery>,
    ) -> Self {
        setup_style(&cc.egui_ctx);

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

        // Tema: preferencia guardada + lectura inicial + observador del portal.
        let (theme_tx, theme_rx) = std::sync::mpsc::channel();
        let system_theme = theme::read_system_theme().unwrap_or(Theme::Dark);
        theme::spawn_system_theme_watcher(theme_tx, cc.egui_ctx.clone());
        let theme_mode = theme::load_theme_mode();

        let icon_tex = load_app_texture(&cc.egui_ctx);
        Self {
            state,
            server,
            vm,
            flags,
            _tray: tray,
            discovery,
            icon_tex,
            show_details: false,
            show_help: false,
            theme_mode,
            system_theme,
            active_theme: None,
            theme_rx,
        }
    }

    fn snapshot(&self) -> Snapshot {
        let st = lock(&self.state);
        Snapshot {
            hostname: st.hostname.clone(),
            ips: st.ips.clone(),
            port: st.port,
            vm_status: st.vm_status.clone(),
            client: st.client.clone(),
            audio: st.audio.clone(),
            gain: st.gain,
            muted: st.muted,
            minimize_to_tray: st.minimize_to_tray,
            tray_available: st.tray_available,
            hide_supported: st.hide_supported,
        }
    }

    /// Aplica el tema efectivo (modo elegido + tema del sistema) si cambió.
    fn sync_theme(&mut self, ctx: &egui::Context) {
        while let Ok(system) = self.theme_rx.try_recv() {
            self.system_theme = system;
        }
        let effective = self.theme_mode.resolve(self.system_theme);
        if self.active_theme != Some(effective) {
            ctx.set_theme(effective);
            self.active_theme = Some(effective);
        }
    }
}

impl eframe::App for MicroPhoneApp {
    /// Se ejecuta también con la ventana oculta (minimizada a la bandeja).
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.sync_theme(ctx);
        if self.flags.quit_requested.swap(false, Ordering::SeqCst) {
            // Salida ordenada: avisa al teléfono, desregistra mDNS (esperando el goodbye)
            // y descarga el micrófono virtual antes de terminar el proceso.
            self.server.disconnect_client();
            self.discovery.take();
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
        self.sync_theme(root_ui.ctx());
        let active_theme = self.active_theme.unwrap_or(Theme::Dark);
        let pal = theme::palette(active_theme);

        let snap = self.snapshot();
        let time = root_ui.input(|i| i.time) as f32;

        let mut gain_pct = (snap.gain * 100.0).round().clamp(0.0, 200.0);
        let mut muted = snap.muted;
        let mut minimize_to_tray = snap.minimize_to_tray;
        let mut show_details = self.show_details;
        let mut show_help = self.show_help;
        let mut theme_mode = self.theme_mode;
        let mut disconnect = false;
        let mut retry_vm = false;
        let icon_tex = self.icon_tex.as_ref();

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
            .frame(egui::Frame::new().fill(pal.bg))
            .show(root_ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let avail = ui.available_width();
                        let content_w = (avail - PAGE_MARGIN_X * 2.0).clamp(240.0, CONTENT_MAX_W);
                        let side = ((avail - content_w) / 2.0).max(0.0);
                        ui.horizontal(|ui| {
                            ui.add_space(side);
                            ui.vertical(|ui| {
                                ui.set_width(content_w);
                                ui.add_space(14.0);

                                header(ui, pal, &snap, icon_tex, time);
                                ui.add_space(14.0);

                                let vm_error = match &snap.vm_status {
                                    VmStatus::Error(msg) => Some(msg.clone()),
                                    _ => None,
                                };
                                if let Some(msg) = &vm_error {
                                    error_card(ui, pal, msg, &mut retry_vm);
                                    ui.add_space(12.0);
                                }

                                if let Some(client) = &snap.client {
                                    connected_hero(ui, pal, client, time, &mut disconnect);
                                    ui.add_space(12.0);
                                    audio_card(ui, pal, &snap, &mut gain_pct, &mut muted);
                                    ui.add_space(12.0);
                                } else if vm_error.is_none() {
                                    waiting_hero(ui, pal, &snap, time, &mut show_help);
                                    ui.add_space(12.0);
                                }

                                details_section(ui, pal, &snap, &mut show_details);
                                ui.add_space(10.0);
                                footer(
                                    ui,
                                    pal,
                                    &snap,
                                    &mut minimize_to_tray,
                                    &mut theme_mode,
                                );
                                ui.add_space(10.0);
                            });
                        });
                    });
            });

        {
            let mut st = lock(&self.state);
            st.gain = (gain_pct / 100.0).clamp(0.0, 2.0);
            st.muted = muted;
            st.minimize_to_tray = minimize_to_tray;
        }
        self.show_details = show_details;
        self.show_help = show_help;

        if theme_mode != self.theme_mode {
            self.theme_mode = theme_mode;
            theme::save_theme_mode(theme_mode);
            self.sync_theme(root_ui.ctx());
            root_ui.ctx().request_repaint();
        }

        if disconnect {
            self.server.disconnect_client();
        }
        if retry_vm {
            start_vm(&mut self.vm, &self.state);
        }

        let interval = if snap.client.is_some() { 50 } else { 100 };
        root_ui
            .ctx()
            .request_repaint_after(Duration::from_millis(interval));
    }
}

// ============================ Secciones ============================

fn header(
    ui: &mut egui::Ui,
    pal: &Palette,
    snap: &Snapshot,
    icon: Option<&egui::TextureHandle>,
    time: f32,
) {
    ui.horizontal(|ui| {
        if let Some(tex) = icon {
            let img = egui::Image::new(egui::load::SizedTexture::new(tex.id(), Vec2::splat(36.0)));
            ui.add(img);
            ui.add_space(2.0);
        }
        ui.vertical(|ui| {
            ui.add_space(1.0);
            ui.label(rich("MicroPhone", semi(21.0), pal.text));
            ui.label(rich("Micrófono para Linux", reg(12.0), pal.text_3));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let active = snap.client.is_some() && snap.vm_status == VmStatus::Running;
            let (label, fg, bg) = match &snap.vm_status {
                VmStatus::Error(_) => ("Error", pal.red, alpha(pal.red, 28)),
                _ if snap.client.is_some() => ("Activo", pal.accent, alpha(pal.accent, 26)),
                VmStatus::Running => ("Esperando", pal.text_2, pal.pill_neutral_bg),
                VmStatus::Starting => ("Iniciando", pal.amber, alpha(pal.amber, 24)),
                VmStatus::Stopped => ("Inactivo", pal.text_2, pal.pill_neutral_bg),
            };
            status_pill(ui, label, fg, bg, time, active);
        });
    });
}

fn status_pill(ui: &mut egui::Ui, label: &str, fg: Color32, bg: Color32, time: f32, pulsing: bool) {
    // Se dibuja a medida (sin layout interno) para que no se estire dentro del
    // encabezado y para que el punto quede siempre a la izquierda del texto.
    let galley = ui.painter().layout_no_wrap(label.to_owned(), med(12.0), fg);
    let height = 26.0;
    let width = 12.0 + 7.0 + 6.0 + galley.size().x + 12.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(13), bg);
    let a = if pulsing {
        0.55 + 0.45 * (0.5 + 0.5 * (time * 2.6).sin())
    } else {
        1.0
    };
    let dot_x = rect.left() + 12.0 + 3.5;
    p.circle_filled(Pos2::new(dot_x, rect.center().y), 3.5, fg.gamma_multiply(a));
    p.galley(
        Pos2::new(dot_x + 3.5 + 6.0, rect.center().y - galley.size().y / 2.0),
        galley,
        fg,
    );
}

fn connected_hero(
    ui: &mut egui::Ui,
    pal: &Palette,
    c: &ClientInfo,
    time: f32,
    disconnect: &mut bool,
) {
    card_variant(ui, pal, CardKind::Hero, |ui| {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(46.0), Sense::hover());
            ui.painter()
                .circle_filled(rect.center(), 23.0, pal.accent_dark);
            paint_phone_icon(ui.painter(), rect.center(), 20.0, pal.accent);
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.add_space(1.0);
                ui.label(rich(c.device.as_str(), semi(19.0), pal.text));
                ui.add_space(2.0);
                let audio_on = c
                    .last_audio
                    .map(|t| t.elapsed() < Duration::from_millis(1500))
                    .unwrap_or(false);
                let net = if c.transport == "tcp" { "USB" } else { "Wi-Fi" };
                let elapsed = fmt_elapsed(c.connected_at.elapsed());
                let (dot_col, line_col, line) = if audio_on {
                    (pal.accent, pal.text_2, format!("En vivo por {net} · {elapsed}"))
                } else {
                    (pal.amber, pal.amber, format!("Sin audio · {elapsed}"))
                };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let (drect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                    let a = if audio_on {
                        0.6 + 0.4 * (0.5 + 0.5 * (time * 2.8).sin())
                    } else {
                        1.0
                    };
                    ui.painter()
                        .circle_filled(drect.center(), 3.5, dot_col.gamma_multiply(a));
                    ui.label(rich(line, reg(13.0), line_col));
                });
            });
        });
        ui.add_space(16.0);
        if soft_button(ui, pal, "Desconectar", SoftButton::Danger, 42.0).clicked() {
            *disconnect = true;
        }
    });
}

fn waiting_hero(
    ui: &mut egui::Ui,
    pal: &Palette,
    snap: &Snapshot,
    time: f32,
    show_help: &mut bool,
) {
    card_variant(ui, pal, CardKind::Default, |ui| {
        // Ilustración: teléfono → puntos animados → computadora
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 76.0), Sense::hover());
        let cx = rect.center().x;
        let cy = rect.center().y;
        let p = ui.painter();
        let left = Pos2::new(cx - 62.0, cy);
        let right = Pos2::new(cx + 62.0, cy);

        let phase = (time * 0.7) % 1.0;
        let ring_r = 24.0 + phase * 13.0;
        let ring_a = ((1.0 - phase) * 70.0) as u8;
        p.circle_stroke(left, ring_r, Stroke::new(1.5, alpha(pal.accent, ring_a)));
        p.circle_filled(left, 23.0, pal.accent_dark);
        paint_phone_icon(p, left, 20.0, pal.accent);
        p.circle_filled(right, 23.0, pal.icon_badge);
        paint_computer_icon(p, right, 21.0, pal.text_2);

        for i in 0..3 {
            let x = cx - 16.0 + i as f32 * 16.0;
            let ph = (time * 1.6 - i as f32 * 0.35).rem_euclid(1.0);
            let a = 0.25 + 0.75 * (0.5 + 0.5 * (ph * std::f32::consts::TAU).sin());
            p.circle_filled(Pos2::new(x, cy), 2.2, pal.accent.gamma_multiply(a));
        }

        ui.add_space(8.0);
        ui.vertical_centered(|ui| {
            ui.label(rich("Esperando tu teléfono…", semi(18.0), pal.text));
        });
        ui.add_space(4.0);

        let text = format!(
            "Abrí MicroPhone en tu teléfono y tocá «{}» en la lista.",
            snap.hostname
        );
        let g = ui
            .painter()
            .layout(text, reg(13.0), pal.text_2, ui.available_width().min(360.0));
        let (irect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), g.size().y), Sense::hover());
        ui.painter().galley(
            Pos2::new(irect.center().x - g.size().x / 2.0, irect.top()),
            g,
            pal.text_2,
        );

        ui.add_space(12.0);
        centered_pulse_text(ui, "Buscando en tu red local…", pal.accent, pal.text_3, time);
        ui.add_space(10.0);

        ui.vertical_centered(|ui| {
            let link = if *show_help {
                "Ocultar ayuda"
            } else {
                "¿No aparece tu computadora?"
            };
            if ui.link(rich(link, med(12.5), pal.accent)).clicked() {
                *show_help = !*show_help;
            }
        });

        if *show_help {
            ui.add_space(12.0);
            divider(ui, pal);
            ui.add_space(10.0);
            ui.label(rich(
                "Verificá que ambas apps estén abiertas y en la misma red Wi-Fi. Si el router bloquea el descubrimiento, en el teléfono abrí «¿No aparece tu computadora?» e ingresá una de estas direcciones:",
                reg(12.0),
                pal.text_2,
            ));
            ui.add_space(6.0);
            if snap.ips.is_empty() {
                ui.label(rich("Sin direcciones de red detectadas", reg(12.5), pal.amber));
            } else {
                for ip in &snap.ips {
                    ui.label(rich(format!("{ip}:{}", snap.port), med(12.5), pal.text));
                }
            }
        }
    });
}

fn error_card(ui: &mut egui::Ui, pal: &Palette, msg: &str, retry: &mut bool) {
    card_custom(ui, pal.danger_bg, pal.danger_border, |ui| {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
            let c = rect.center();
            ui.painter().circle_filled(c, 15.0, alpha(pal.red, 40));
            ui.painter().line_segment(
                [Pos2::new(c.x, c.y - 5.5), Pos2::new(c.x, c.y + 1.0)],
                Stroke::new(2.0, pal.red),
            );
            ui.painter().circle_filled(Pos2::new(c.x, c.y + 4.8), 1.4, pal.red);
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.label(rich("Micrófono virtual inactivo", semi(15.0), pal.danger_text));
                ui.label(rich(msg, reg(12.2), pal.danger_text_2));
            });
        });
        ui.add_space(12.0);
        if soft_button(ui, pal, "Reintentar", SoftButton::Accent, 38.0).clicked() {
            *retry = true;
        }
    });
}

fn audio_card(
    ui: &mut egui::Ui,
    pal: &Palette,
    snap: &Snapshot,
    gain_pct: &mut f32,
    muted: &mut bool,
) {
    let a = &snap.audio;
    card_variant(ui, pal, CardKind::Default, |ui| {
        ui.horizontal(|ui| {
            ui.label(rich("Audio", semi(14.0), pal.text));
            if *muted {
                ui.add_space(2.0);
                tiny_pill(ui, "Silenciado", pal.amber, alpha(pal.amber, 24));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let peak_db = to_db(a.peak);
                let peak_text = if peak_db <= -59.5 {
                    "Pico -60 dBFS".to_string()
                } else {
                    format!("Pico {:.0} dBFS", peak_db)
                };
                ui.label(rich(peak_text, reg(12.0), pal.text_3));
            });
        });
        ui.add_space(10.0);
        meter_widget(ui, pal, a.rms, a.peak, *muted);
        ui.add_space(12.0);
        gain_slider(ui, pal, gain_pct);
        ui.add_space(4.0);
        toggle_row(ui, pal, "mute-toggle", "Silenciar micrófono", muted, true);
        ui.add_space(12.0);
        divider(ui, pal);
        ui.add_space(12.0);
        stats_row(ui, pal, a, snap.client.is_some());
    });
}

fn tiny_pill(ui: &mut egui::Ui, text: &str, fg: Color32, bg: Color32) {
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(100))
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(rich(text, med(10.5), fg));
        });
}

fn meter_widget(ui: &mut egui::Ui, pal: &Palette, rms: f32, peak: f32, muted: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 14.0), Sense::hover());
    let track = Rect::from_min_max(
        Pos2::new(rect.left(), rect.top() + 3.0),
        Pos2::new(rect.right(), rect.bottom() - 3.0),
    );
    let p = ui.painter();
    let radius = CornerRadius::same(4);
    p.rect_filled(track, radius, pal.track);

    let rms_db = to_db(rms);
    let t = meter_pos(rms_db);
    if t > 0.001 {
        let fill_col = if muted {
            pal.muted_fill
        } else if rms_db >= -3.0 {
            pal.red
        } else if rms_db >= -12.0 {
            pal.amber
        } else {
            pal.accent
        };
        let w = (track.width() * t).max(4.0);
        let frect = Rect::from_min_size(track.min, Vec2::new(w, track.height()));
        p.rect_filled(frect, radius, fill_col);
    }

    let peak_db = to_db(peak);
    if peak >= 0.001 {
        let x = track.left() + track.width() * meter_pos(peak_db);
        let col = if muted { pal.text_3 } else { pal.peak_marker };
        p.line_segment(
            [Pos2::new(x, rect.top() + 1.0), Pos2::new(x, rect.bottom() - 1.0)],
            Stroke::new(2.0, col),
        );
    }
}

fn gain_slider(ui: &mut egui::Ui, pal: &Palette, value: &mut f32) {
    ui.horizontal(|ui| {
        ui.label(rich("Ganancia", reg(13.0), pal.text_2));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(rich(format!("{:.0} %", *value), med(13.0), pal.text));
        });
    });
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::hover());
    let slider_id = ui.make_persistent_id("gain-slider");
    let resp = ui.interact(rect, slider_id, Sense::click_and_drag());
    let (min, max) = (0.0f32, 200.0f32);
    if resp.double_clicked() {
        *value = 100.0;
    } else if resp.clicked() || resp.dragged() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            *value = (min + t * (max - min)).round();
        }
    }
    let t = ((*value - min) / (max - min)).clamp(0.0, 1.0);
    let cy = rect.center().y;
    let track = Rect::from_min_max(
        Pos2::new(rect.left(), cy - 2.0),
        Pos2::new(rect.right(), cy + 2.0),
    );
    let p = ui.painter();
    p.rect_filled(track, CornerRadius::same(2), pal.track);
    let knob_x = rect.left() + rect.width() * t;
    if t > 0.0 {
        let frect = Rect::from_min_max(track.min, Pos2::new(knob_x, track.max.y));
        p.rect_filled(frect, CornerRadius::same(2), pal.accent);
    }
    let active = resp.hovered() || resp.dragged();
    if active {
        p.circle_filled(Pos2::new(knob_x, cy), 10.0, alpha(pal.accent, 46));
    }
    let knob_center = Pos2::new(knob_x, cy);
    let knob_fill = if active {
        Color32::WHITE
    } else {
        pal.knob
    };
    p.circle_filled(knob_center, 6.0, knob_fill);
    let knob_stroke = if active { pal.accent } else { pal.knob_border };
    p.circle_stroke(knob_center, 6.0, Stroke::new(1.0, knob_stroke));
    if active {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}

fn toggle_row(
    ui: &mut egui::Ui,
    pal: &Palette,
    id_source: &str,
    label: &str,
    value: &mut bool,
    enabled: bool,
) -> bool {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::hover());
    let id = ui.make_persistent_id(id_source);
    let resp = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    let mut changed = false;
    if enabled && resp.clicked() {
        *value = !*value;
        changed = true;
    }
    let label_col = if !enabled {
        pal.text_3
    } else if resp.hovered() {
        pal.text
    } else {
        pal.text_2
    };
    let p = ui.painter();
    p.text(
        Pos2::new(rect.left(), rect.center().y),
        Align2::LEFT_CENTER,
        label,
        reg(13.0),
        label_col,
    );
    let sw_w = 36.0;
    let sw_h = 20.0;
    let sw = Rect::from_min_size(
        Pos2::new(rect.right() - sw_w, rect.center().y - sw_h / 2.0),
        Vec2::new(sw_w, sw_h),
    );
    let t = if enabled {
        ui.ctx().animate_bool_with_time(id.with("anim"), *value, 0.12)
    } else {
        0.0
    };
    let track_col = if enabled {
        lerp_color(pal.toggle_off, pal.accent, t)
    } else {
        pal.track
    };
    p.rect_filled(sw, CornerRadius::same(10), track_col);
    let knob_x = sw.left() + 10.0 + t * (sw_w - 20.0);
    let knob_col = if enabled { pal.knob } else { pal.text_3 };
    p.circle_filled(Pos2::new(knob_x, sw.center().y), 7.0, knob_col);
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    changed
}

fn stats_row(ui: &mut egui::Ui, pal: &Palette, a: &AudioStats, connected: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::hover());
    let gap = 12.0;
    let col_w = (rect.width() - gap * 3.0) / 4.0;
    let p = ui.painter();
    let items: [(&str, String, Color32); 4] = [
        (
            "Recibidos",
            a.received.to_string(),
            if a.received > 0 { pal.text } else { pal.text_3 },
        ),
        (
            "Perdidos",
            a.lost.to_string(),
            if a.lost > 0 { pal.amber } else { pal.text_3 },
        ),
        (
            "Descartados",
            a.dropped.to_string(),
            if a.dropped > 0 { pal.amber } else { pal.text_3 },
        ),
        (
            "Búfer",
            format!("{} ms", a.buffer_ms),
            if connected { pal.text } else { pal.text_3 },
        ),
    ];
    for (i, (label, value, color)) in items.iter().enumerate() {
        let x = rect.left() + i as f32 * (col_w + gap);
        p.text(
            Pos2::new(x, rect.top()),
            Align2::LEFT_TOP,
            value.as_str(),
            semi(15.5),
            *color,
        );
        p.text(
            Pos2::new(x, rect.top() + 20.0),
            Align2::LEFT_TOP,
            *label,
            reg(11.5),
            pal.text_3,
        );
    }
}

fn details_section(ui: &mut egui::Ui, pal: &Palette, snap: &Snapshot, open: &mut bool) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click());
    if resp.clicked() {
        *open = !*open;
    }
    let col = if resp.hovered() { pal.text_2 } else { pal.text_3 };
    let p = ui.painter();
    let c = Pos2::new(rect.left() + 6.0, rect.center().y);
    let chev = if *open {
        vec![
            Pos2::new(c.x - 3.5, c.y - 1.5),
            Pos2::new(c.x, c.y + 2.0),
            Pos2::new(c.x + 3.5, c.y - 1.5),
        ]
    } else {
        vec![
            Pos2::new(c.x - 1.5, c.y - 3.5),
            Pos2::new(c.x + 2.0, c.y),
            Pos2::new(c.x - 1.5, c.y + 3.5),
        ]
    };
    p.add(egui::Shape::line(chev, Stroke::new(1.6, col)));
    p.text(
        Pos2::new(rect.left() + 18.0, rect.center().y),
        Align2::LEFT_CENTER,
        "Detalles técnicos",
        med(12.5),
        col,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    if *open {
        ui.add_space(6.0);
        card_variant(ui, pal, CardKind::Default, |ui| {
            let vm_label = match &snap.vm_status {
                VmStatus::Running => "Activo",
                VmStatus::Error(_) => "Error",
                _ => "Inactivo",
            };
            detail_row(
                ui,
                pal,
                "Servidor",
                &format!("Activo · puerto {} (TCP/UDP)", snap.port),
            );
            detail_row(
                ui,
                pal,
                "Micrófono virtual",
                &format!("{vm_label} · fuente «MicroPhone»"),
            );
            detail_row(ui, pal, "Este equipo", &snap.hostname);
            if snap.ips.is_empty() {
                detail_row(ui, pal, "Direcciones", "sin red detectada");
            } else {
                for (i, ip) in snap.ips.iter().enumerate() {
                    let key = if i == 0 { "Dirección" } else { "" };
                    detail_row(ui, pal, key, &format!("{ip}:{}", snap.port));
                }
            }
            if let Some(c) = &snap.client {
                detail_row(
                    ui,
                    pal,
                    "Cliente",
                    &format!("{} · {} · {}", c.device, c.addr, c.transport_label()),
                );
            }
            detail_row(ui, pal, "Formato", "PCM s16le · 48 kHz · mono · 10 ms");
        });
    }
}

fn detail_row(ui: &mut egui::Ui, pal: &Palette, key: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(rich(key, reg(12.0), pal.text_3));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(rich(value, med(12.0), pal.text_2));
        });
    });
}

fn footer(
    ui: &mut egui::Ui,
    pal: &Palette,
    snap: &Snapshot,
    minimize: &mut bool,
    theme_mode: &mut ThemeMode,
) {
    theme_selector(ui, pal, theme_mode);
    ui.add_space(4.0);

    let enabled = snap.tray_available && snap.hide_supported;
    toggle_row(
        ui,
        pal,
        "tray-toggle",
        "Mantener abierto en la bandeja al cerrar",
        minimize,
        enabled,
    );
    if !snap.tray_available {
        ui.label(rich(
            "La bandeja del sistema no está disponible en este entorno.",
            reg(11.0),
            pal.amber,
        ));
    } else if !snap.hide_supported {
        ui.label(rich(
            "Este entorno Wayland no permite ocultar la ventana; cerrarla cierra la app.",
            reg(11.0),
            pal.text_3,
        ));
    }
    ui.add_space(6.0);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.label(rich(
            format!("v{}", env!("CARGO_PKG_VERSION")),
            reg(11.0),
            pal.text_3,
        ));
    });
}

/// Control segmentado Auto / Claro / Oscuro.
fn theme_selector(ui: &mut egui::Ui, pal: &Palette, mode: &mut ThemeMode) -> bool {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::hover());
    let options: [(ThemeMode, &str); 3] = [
        (ThemeMode::Auto, "Auto"),
        (ThemeMode::Light, "Claro"),
        (ThemeMode::Dark, "Oscuro"),
    ];
    let font = med(12.0);
    let widths: Vec<f32> = options
        .iter()
        .map(|(_, label)| {
            ui.painter()
                .layout_no_wrap((*label).to_owned(), font.clone(), pal.text)
                .size()
                .x
                + 24.0
        })
        .collect();
    let total: f32 = widths.iter().sum::<f32>() + 4.0;
    let track = Rect::from_min_size(
        Pos2::new(rect.right() - total, rect.center().y - 14.0),
        Vec2::new(total, 28.0),
    );

    // Interacción primero (sin préstamos de painter activos).
    let mut segs: Vec<(Rect, egui::Response)> = Vec::with_capacity(3);
    let mut x = track.left() + 2.0;
    for (i, (_, _)) in options.iter().enumerate() {
        let seg = Rect::from_min_size(
            Pos2::new(x, track.top() + 2.0),
            Vec2::new(widths[i], 24.0),
        );
        let id = ui.make_persistent_id(("theme-seg", i));
        let resp = ui.interact(seg, id, Sense::click());
        segs.push((seg, resp));
        x += widths[i];
    }

    let mut changed = false;
    for (i, (m, _)) in options.iter().enumerate() {
        if segs[i].1.clicked() && *m != *mode {
            *mode = *m;
            changed = true;
        }
    }

    let p = ui.painter();
    p.text(
        Pos2::new(rect.left(), rect.center().y),
        Align2::LEFT_CENTER,
        "Tema",
        reg(13.0),
        pal.text_2,
    );
    p.rect_filled(track, CornerRadius::same(9), pal.track);
    for (i, (m, label)) in options.iter().enumerate() {
        let (seg, resp) = &segs[i];
        let selected = *m == *mode;
        if selected {
            p.rect_filled(*seg, CornerRadius::same(7), pal.segment_selected);
        }
        let col = if selected {
            pal.text
        } else if resp.hovered() {
            pal.text_2
        } else {
            pal.text_3
        };
        let g = p.layout_no_wrap((*label).to_owned(), font.clone(), col);
        p.galley(
            Pos2::new(
                seg.center().x - g.size().x / 2.0,
                seg.center().y - g.size().y / 2.0,
            ),
            g,
            col,
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
    }
    changed
}

// ============================ Utilidades de dibujo ============================

enum CardKind {
    Default,
    Hero,
}

fn card_variant(ui: &mut egui::Ui, pal: &Palette, kind: CardKind, add: impl FnOnce(&mut egui::Ui)) {
    let (fill, border) = match kind {
        CardKind::Default => (pal.card, pal.border),
        CardKind::Hero => (pal.card_hero, pal.border_hero),
    };
    card_custom(ui, fill, border, add);
}

fn card_custom(
    ui: &mut egui::Ui,
    fill: Color32,
    border: Color32,
    add: impl FnOnce(&mut egui::Ui),
) {
    egui::Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::same(18))
        .stroke(Stroke::new(1.0, border))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

fn divider(ui: &mut egui::Ui, pal: &Palette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .line_segment([rect.left_center(), rect.right_center()], Stroke::new(1.0, pal.border));
}

enum SoftButton {
    Danger,
    Accent,
}

fn soft_button(
    ui: &mut egui::Ui,
    pal: &Palette,
    label: &str,
    kind: SoftButton,
    height: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
    let (bg, bg_hover, border, fg) = match kind {
        SoftButton::Danger => (
            alpha(pal.red, 26),
            alpha(pal.red, 48),
            alpha(pal.red, 96),
            pal.danger_fg,
        ),
        SoftButton::Accent => (
            alpha(pal.accent, 28),
            alpha(pal.accent, 52),
            alpha(pal.accent, 110),
            pal.accent,
        ),
    };
    let hovered = resp.hovered();
    let p = ui.painter();
    let radius = CornerRadius::same(10);
    p.rect_filled(rect, radius, if hovered { bg_hover } else { bg });
    p.rect_stroke(rect, radius, Stroke::new(1.0, border), StrokeKind::Inside);
    let color = if resp.is_pointer_button_down_on() {
        fg.gamma_multiply(0.85)
    } else {
        fg
    };
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        semi(13.5),
        color,
    );
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn centered_pulse_text(
    ui: &mut egui::Ui,
    text: &str,
    dot: Color32,
    text_col: Color32,
    time: f32,
) {
    let g = ui
        .painter()
        .layout_no_wrap(text.to_owned(), reg(12.0), text_col);
    let total = 8.0 + 6.0 + g.size().x;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 18.0), Sense::hover());
    let x = rect.center().x - total / 2.0;
    let cy = rect.center().y;
    let a = 0.45 + 0.55 * (0.5 + 0.5 * (time * 3.0).sin());
    ui.painter()
        .circle_filled(Pos2::new(x + 4.0, cy), 3.0, dot.gamma_multiply(a));
    ui.painter()
        .galley(Pos2::new(x + 14.0, cy - g.size().y / 2.0), g, text_col);
}

fn paint_phone_icon(p: &egui::Painter, c: Pos2, size: f32, color: Color32) {
    let s = size / 24.0;
    let rect = Rect::from_center_size(c, Vec2::new(12.0 * s, 19.0 * s));
    p.rect_stroke(
        rect,
        CornerRadius::same((4.0 * s).max(1.0) as u8),
        Stroke::new((1.9 * s).max(1.2), color),
        StrokeKind::Inside,
    );
    let y = rect.bottom() - 3.0 * s;
    p.line_segment(
        [Pos2::new(c.x - 2.2 * s, y), Pos2::new(c.x + 2.2 * s, y)],
        Stroke::new((1.6 * s).max(1.0), color),
    );
}

fn paint_computer_icon(p: &egui::Painter, c: Pos2, size: f32, color: Color32) {
    let s = size / 24.0;
    let screen = Rect::from_center_size(Pos2::new(c.x, c.y - 2.0 * s), Vec2::new(21.0 * s, 14.0 * s));
    let stroke = Stroke::new((1.9 * s).max(1.2), color);
    p.rect_stroke(
        screen,
        CornerRadius::same((2.5 * s).max(1.0) as u8),
        stroke,
        StrokeKind::Inside,
    );
    p.line_segment(
        [
            Pos2::new(c.x, screen.bottom()),
            Pos2::new(c.x, screen.bottom() + 4.0 * s),
        ],
        stroke,
    );
    p.line_segment(
        [
            Pos2::new(c.x - 5.0 * s, screen.bottom() + 4.0 * s),
            Pos2::new(c.x + 5.0 * s, screen.bottom() + 4.0 * s),
        ],
        Stroke::new((2.0 * s).max(1.2), color),
    );
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

fn to_db(v: f32) -> f32 {
    if v <= 0.001 {
        -60.0
    } else {
        (20.0 * v.log10()).clamp(-60.0, 0.0)
    }
}

fn meter_pos(db: f32) -> f32 {
    ((db + 60.0) / 60.0).clamp(0.0, 1.0)
}

fn fmt_elapsed(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

fn load_app_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let data = include_bytes!("../assets/icon-64.png");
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
    let image =
        egui::ColorImage::from_rgba_unmultiplied([info.width as usize, info.height as usize], &rgba);
    Some(ctx.load_texture("app-icon", image, egui::TextureOptions::LINEAR))
}
