//! Temas (oscuro/claro), preferencia persistida y detección del esquema de color
//! del sistema vía el XDG Desktop Portal (`org.freedesktop.portal.Settings`).
//!
//! La app usa el backend X11/XWayland para poder ocultarse en la bandeja, y en
//! ese backend winit no informa el tema del sistema; por eso consultamos el
//! portal directamente y escuchamos la señal `SettingChanged` para actualizar
//! el tema en vivo.

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::thread;

use eframe::egui::{self, Color32, Theme};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    /// Sigue la preferencia del sistema (portal / fallback oscuro).
    #[default]
    Auto,
    Light,
    Dark,
}

impl ThemeMode {
    pub fn resolve(self, system: Theme) -> Theme {
        match self {
            ThemeMode::Auto => system,
            ThemeMode::Light => Theme::Light,
            ThemeMode::Dark => Theme::Dark,
        }
    }
}

/// Colores de un tema. Todos los widgets propios se pintan con esta paleta.
pub struct Palette {
    pub bg: Color32,
    pub card: Color32,
    pub card_hero: Color32,
    pub border: Color32,
    pub border_hero: Color32,
    pub track: Color32,
    pub toggle_off: Color32,
    pub text: Color32,
    pub text_2: Color32,
    pub text_3: Color32,
    pub accent: Color32,
    pub accent_dark: Color32,
    pub amber: Color32,
    pub red: Color32,
    pub danger_bg: Color32,
    pub danger_border: Color32,
    pub danger_text: Color32,
    pub danger_text_2: Color32,
    /// Texto del botón "Desconectar" (rojo suave).
    pub danger_fg: Color32,
    pub pill_neutral_bg: Color32,
    pub segment_selected: Color32,
    pub muted_fill: Color32,
    pub icon_badge: Color32,
    pub knob: Color32,
    pub knob_border: Color32,
    pub peak_marker: Color32,
    /// Color del tirador de la barra de scroll (la barra flotante de egui usa
    /// `fg_stroke` de los widgets inactivo/hover/activo como color del handle).
    pub scroll_handle: Color32,
    pub scroll_handle_hover: Color32,
    pub scroll_handle_active: Color32,
}

pub static DARK: Palette = Palette {
    bg: Color32::from_rgb(14, 16, 21),
    card: Color32::from_rgb(22, 26, 33),
    card_hero: Color32::from_rgb(19, 31, 31),
    border: Color32::from_rgb(37, 42, 53),
    border_hero: Color32::from_rgb(44, 92, 82),
    track: Color32::from_rgb(35, 41, 52),
    toggle_off: Color32::from_rgb(45, 52, 65),
    text: Color32::from_rgb(234, 237, 244),
    text_2: Color32::from_rgb(174, 183, 200),
    text_3: Color32::from_rgb(138, 147, 166),
    accent: Color32::from_rgb(52, 199, 163),
    accent_dark: Color32::from_rgb(14, 52, 45),
    amber: Color32::from_rgb(245, 180, 70),
    red: Color32::from_rgb(240, 105, 105),
    danger_bg: Color32::from_rgb(40, 27, 30),
    danger_border: Color32::from_rgb(92, 52, 58),
    danger_text: Color32::from_rgb(255, 201, 201),
    danger_text_2: Color32::from_rgb(240, 214, 214),
    danger_fg: Color32::from_rgb(255, 184, 184),
    pill_neutral_bg: Color32::from_rgb(30, 35, 44),
    segment_selected: Color32::from_rgb(52, 60, 75),
    muted_fill: Color32::from_rgb(96, 104, 120),
    icon_badge: Color32::from_rgb(30, 35, 45),
    knob: Color32::from_rgb(232, 236, 243),
    knob_border: Color32::from_rgb(232, 236, 243),
    peak_marker: Color32::from_rgb(255, 255, 255),
    scroll_handle: Color32::from_rgb(102, 112, 130),
    scroll_handle_hover: Color32::from_rgb(150, 160, 178),
    scroll_handle_active: Color32::from_rgb(200, 208, 222),
};

pub static LIGHT: Palette = Palette {
    bg: Color32::from_rgb(243, 245, 248),
    card: Color32::from_rgb(255, 255, 255),
    card_hero: Color32::from_rgb(239, 250, 246),
    border: Color32::from_rgb(226, 230, 238),
    border_hero: Color32::from_rgb(170, 220, 208),
    track: Color32::from_rgb(228, 232, 240),
    toggle_off: Color32::from_rgb(203, 211, 224),
    text: Color32::from_rgb(20, 24, 33),
    text_2: Color32::from_rgb(75, 85, 103),
    text_3: Color32::from_rgb(102, 112, 133),
    accent: Color32::from_rgb(8, 127, 105),
    accent_dark: Color32::from_rgb(213, 242, 234),
    amber: Color32::from_rgb(150, 96, 0),
    red: Color32::from_rgb(197, 48, 48),
    danger_bg: Color32::from_rgb(253, 236, 236),
    danger_border: Color32::from_rgb(240, 185, 185),
    danger_text: Color32::from_rgb(166, 34, 34),
    danger_text_2: Color32::from_rgb(122, 45, 45),
    danger_fg: Color32::from_rgb(166, 34, 34),
    pill_neutral_bg: Color32::from_rgb(233, 236, 242),
    segment_selected: Color32::from_rgb(255, 255, 255),
    muted_fill: Color32::from_rgb(169, 177, 191),
    icon_badge: Color32::from_rgb(234, 238, 244),
    knob: Color32::from_rgb(255, 255, 255),
    knob_border: Color32::from_rgb(176, 185, 200),
    peak_marker: Color32::from_rgb(28, 35, 48),
    scroll_handle: Color32::from_rgb(186, 194, 208),
    scroll_handle_hover: Color32::from_rgb(140, 150, 168),
    scroll_handle_active: Color32::from_rgb(100, 112, 132),
};

pub fn palette(theme: Theme) -> &'static Palette {
    match theme {
        Theme::Dark => &DARK,
        Theme::Light => &LIGHT,
    }
}

// ------------------------- Persistencia del modo -------------------------

#[derive(Serialize, Deserialize, Default)]
struct ConfigFile {
    #[serde(default)]
    theme: ThemeMode,
}

fn config_path() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from) {
        if dir.is_absolute() {
            return dir.join("microphone").join("config.json");
        }
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".config").join("microphone").join("config.json")
}

pub fn load_theme_mode() -> ThemeMode {
    fs::read_to_string(config_path())
        .ok()
        .and_then(|s| serde_json::from_str::<ConfigFile>(&s).ok())
        .map(|c| c.theme)
        .unwrap_or_default()
}

pub fn save_theme_mode(mode: ThemeMode) {
    let path = config_path();
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_string_pretty(&ConfigFile { theme: mode }) {
        let _ = fs::write(path, json);
    }
}

// ------------------------- Detección del tema del sistema -------------------------

fn theme_from_u32(n: u32) -> Option<Theme> {
    match n {
        1 => Some(Theme::Dark),
        2 => Some(Theme::Light),
        _ => None,
    }
}

fn read_color_scheme(proxy: &zbus::blocking::Proxy<'_>) -> Option<Theme> {
    use zbus::zvariant::OwnedValue;
    // ReadOne existe desde la versión 2 del portal Settings (xdg-desktop-portal 1.17+).
    let value: OwnedValue = proxy
        .call("ReadOne", &("org.freedesktop.appearance", "color-scheme"))
        .ok()?;
    let n = u32::try_from(value).ok()?;
    theme_from_u32(n)
}

/// Consulta puntual del esquema de color del sistema (para aplicar el tema
/// correcto desde el primer frame, sin parpadeo).
pub fn read_system_theme() -> Option<Theme> {
    let conn = zbus::blocking::Connection::session().ok()?;
    let proxy = zbus::blocking::Proxy::new(
        &conn,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Settings",
    )
    .ok()?;
    read_color_scheme(&proxy)
}

/// Consulta el esquema de color actual y queda escuchando cambios del sistema.
/// Envía el tema por `tx` y despierta la interfaz con `ctx.request_repaint()`.
pub fn spawn_system_theme_watcher(tx: Sender<Theme>, ctx: egui::Context) {
    let _ = thread::Builder::new()
        .name("microphone-theme".into())
        .spawn(move || {
            let Ok(conn) = zbus::blocking::Connection::session() else {
                return;
            };
            let Ok(proxy) = zbus::blocking::Proxy::new(
                &conn,
                "org.freedesktop.portal.Desktop",
                "/org/freedesktop/portal/desktop",
                "org.freedesktop.portal.Settings",
            ) else {
                return;
            };
            if let Some(theme) = read_color_scheme(&proxy) {
                let _ = tx.send(theme);
                ctx.request_repaint();
            }
            let Ok(signals) = proxy.receive_signal("SettingChanged") else {
                return;
            };
            for _msg in signals {
                if let Some(theme) = read_color_scheme(&proxy) {
                    let _ = tx.send(theme);
                    ctx.request_repaint();
                }
            }
        });
}


