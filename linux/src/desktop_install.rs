//! Integración con el escritorio (estándar XDG): entrada en el menú de
//! aplicaciones e íconos con el identificador `com.microphone.app`.
//!
//! Se usa este identificador (en vez del nombre «microphone», que es el que
//! deriva Gearlever del nombre visible) porque en los temas de íconos de KDE
//! existe un ícono llamado `microphone` (el micrófono genérico de los applets);
//! al chocar los nombres, el menú de KDE (Kickoff/KRunner) muestra ese ícono
//! del tema en lugar del de la app.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const APP_ID: &str = "com.microphone.app";
const APPIMAGE_BASENAME: &str = "MicroPhone.AppImage";

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn data_home() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
        if dir.is_absolute() {
            return dir;
        }
    }
    home_dir().join(".local").join("share")
}

fn bin_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_BIN_HOME").map(PathBuf::from) {
        if dir.is_absolute() {
            return dir;
        }
    }
    home_dir().join(".local").join("bin")
}

fn desktop_dir() -> PathBuf {
    data_home().join("applications")
}

fn icon_dir(size: &str) -> PathBuf {
    data_home()
        .join("icons")
        .join("hicolor")
        .join(size)
        .join("apps")
}

const ICONS: [(&str, &[u8]); 3] = [
    ("128x128", include_bytes!("../assets/icon-128.png")),
    ("256x256", include_bytes!("../assets/icon-256.png")),
    ("512x512", include_bytes!("../assets/icon-512.png")),
];

/// Cita un argumento para la clave Exec= según la especificación Desktop Entry.
fn quote_exec(path: &Path) -> String {
    let s = path.to_string_lossy();
    let needs_quotes = s
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '\\' | '$' | '`' | ';' | '&' | '|' | '<' | '>' | '(' | ')' | '*' | '?' | '#'));
    if !needs_quotes {
        return s.into_owned();
    }
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Ruta que se usará en Exec=: si venimos desde un AppImage se copia a
/// `~/.local/bin/MicroPhone.AppImage` (ubicación estable aunque se mueva el
/// archivo descargado); si no, se usa el ejecutable actual.
fn resolve_executable() -> Result<PathBuf, String> {
    if let Some(appimage) = std::env::var_os("APPIMAGE").map(PathBuf::from) {
        if appimage.is_file() {
            let dest = bin_dir().join(APPIMAGE_BASENAME);
            if appimage != dest {
                fs::create_dir_all(bin_dir())
                    .map_err(|e| format!("No se pudo crear {}: {e}", bin_dir().display()))?;
                fs::copy(&appimage, &dest).map_err(|e| {
                    format!(
                        "No se pudo copiar el AppImage a {}: {e}",
                        dest.display()
                    )
                })?;
                let _ = fs::set_permissions(&dest, fs::Permissions::from_mode(0o755));
            }
            return Ok(dest);
        }
    }
    let exe = std::env::current_exe()
        .map_err(|e| format!("No se pudo determinar la ruta del ejecutable: {e}"))?;
    fs::canonicalize(&exe).map_err(|e| format!("No se pudo resolver {}: {e}", exe.display()))
}

fn desktop_entry(exec: &Path) -> String {
    format!(
        "[Desktop Entry]\n\
Type=Application\n\
Name=MicroPhone\n\
GenericName=Micrófono inalámbrico\n\
Comment=Usá tu teléfono Android como micrófono en Linux\n\
Exec={}\n\
Icon={APP_ID}\n\
Terminal=false\n\
Categories=AudioVideo;Audio;Network;\n\
StartupNotify=true\n\
StartupWMClass={APP_ID}\n",
        quote_exec(exec)
    )
}

/// Busca integraciones viejas de Gearlever de esta app (archivo con otro nombre
/// y `X-AppImage-Name=MicroPhone`), para avisar de posibles duplicados.
fn find_legacy_integrations() -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(desktop_dir()) else {
        return found;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
            continue;
        }
        if path.file_name().and_then(|n| n.to_str()) == Some(&format!("{APP_ID}.desktop")) {
            continue;
        }
        if let Ok(content) = fs::read_to_string(&path) {
            let mentions_us = content.lines().any(|l| {
                let l = l.trim();
                l == "X-AppImage-Name=MicroPhone" || l.contains("MicroPhone.AppImage") || l.contains("microphone.appimage")
            });
            if mentions_us && content.contains("MicroPhone") {
                found.push(path);
            }
        }
    }
    found
}

pub fn install() -> Result<(), String> {
    let exec = resolve_executable()?;

    let apps_dir = desktop_dir();
    fs::create_dir_all(&apps_dir)
        .map_err(|e| format!("No se pudo crear {}: {e}", apps_dir.display()))?;
    let desktop_path = apps_dir.join(format!("{APP_ID}.desktop"));
    fs::write(&desktop_path, desktop_entry(&exec))
        .map_err(|e| format!("No se pudo escribir {}: {e}", desktop_path.display()))?;

    for (size, data) in ICONS {
        let dir = icon_dir(size);
        fs::create_dir_all(&dir)
            .map_err(|e| format!("No se pudo crear {}: {e}", dir.display()))?;
        let path = dir.join(format!("{APP_ID}.png"));
        fs::write(&path, data)
            .map_err(|e| format!("No se pudo escribir {}: {e}", path.display()))?;
    }

    // Refrescar índices (si las herramientas existen; si no, KDE los regenera solo).
    let _ = Command::new("update-desktop-database")
        .arg(&apps_dir)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    let _ = Command::new("gtk-update-icon-cache")
        .args(["-f", "-t"])
        .arg(data_home().join("icons").join("hicolor"))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();

    println!("MicroPhone instalado para tu usuario:");
    println!("  ejecutable: {}", exec.display());
    println!("  menú:       {}", desktop_path.display());
    for (size, _) in ICONS {
        println!("  ícono:      {}", icon_dir(size).join(format!("{APP_ID}.png")).display());
    }
    println!();
    println!("Ya podés abrir MicroPhone desde el menú de aplicaciones (buscá «MicroPhone»).");

    let legacy = find_legacy_integrations();
    for path in legacy {
        println!();
        println!(
            "Aviso: se encontró otra integración de MicroPhone en {}.",
            path.display()
        );
        println!(
            "Si la hiciste con Gearlever, quitala desde Gearlever (o borrá ese archivo) para no ver dos entradas en el menú."
        );
    }
    Ok(())
}

pub fn uninstall() -> Result<(), String> {
    let mut removed = 0usize;
    let mut try_remove = |p: PathBuf| -> Result<(), String> {
        match fs::remove_file(&p) {
            Ok(()) => {
                removed += 1;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("No se pudo borrar {}: {e}", p.display())),
        }
        Ok(())
    };

    try_remove(desktop_dir().join(format!("{APP_ID}.desktop")))?;
    for (size, _) in ICONS {
        try_remove(icon_dir(size).join(format!("{APP_ID}.png")))?;
    }
    try_remove(bin_dir().join(APPIMAGE_BASENAME))?;

    let _ = Command::new("update-desktop-database")
        .arg(desktop_dir())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();

    if removed == 0 {
        println!("No se encontró ninguna instalación de MicroPhone para quitar.");
    } else {
        println!("Integración de MicroPhone eliminada ({removed} archivo(s)).");
    }
    Ok(())
}
