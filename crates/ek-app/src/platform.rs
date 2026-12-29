//! Thin glue over `ek-shell` plus well-known locations.
use gpui::Window;
use std::path::{Path, PathBuf};

pub use ek_shell::Drive;

pub fn drives() -> Vec<Drive> {
    ek_shell::drives()
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// `%APPDATA%\Eksplorator` on Windows, `~/.config/eksplorator` elsewhere.
pub fn settings_dir() -> PathBuf {
    match std::env::var_os("APPDATA") {
        Some(a) => PathBuf::from(a).join(ek_core::APP_NAME),
        None => home_dir().join(".config").join("eksplorator"),
    }
}

/// Default favorites: standard user folders that exist.
pub fn known_folders() -> Vec<PathBuf> {
    let h = home_dir();
    ["Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos"]
        .iter()
        .map(|n| h.join(n))
        .filter(|p| p.is_dir())
        .collect()
}

/// Polish display names for the standard folders; otherwise the folder name.
pub fn display_name(p: &Path) -> String {
    if p.as_os_str().is_empty() {
        return ek_core::tr("Ten komputer", "This PC").into();
    }
    if let Some(v) = ek_core::virt::Virtual::parse(p) {
        return v.label();
    }
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned());
    match name.as_deref() {
        Some("Desktop") => ek_core::tr("Pulpit", "Desktop").into(),
        Some("Documents") => ek_core::tr("Dokumenty", "Documents").into(),
        Some("Downloads") => ek_core::tr("Pobrane", "Downloads").into(),
        Some("Pictures") => ek_core::tr("Obrazy", "Pictures").into(),
        Some("Music") => ek_core::tr("Muzyka", "Music").into(),
        Some("Videos") => ek_core::tr("Wideo", "Videos").into(),
        Some(n) => n.into(),
        None => p.to_string_lossy().into_owned(), // drive root, e.g. "C:\"
    }
}

pub fn hwnd(window: &Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

/// Screen coordinates (physical pixels) of a point in the window.
pub fn to_screen(window: &Window, p: gpui::Point<gpui::Pixels>) -> (i32, i32) {
    let b = window.bounds();
    let s = window.scale_factor();
    (
        ((f32::from(b.origin.x) + f32::from(p.x)) * s) as i32,
        ((f32::from(b.origin.y) + f32::from(p.y)) * s) as i32,
    )
}
