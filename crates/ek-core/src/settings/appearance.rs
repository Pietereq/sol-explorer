//! How the window looks beyond the theme file: light/dark/system mode, accent override,
//! window backdrop (Mica/blur), title bar and surface styles. `effective_theme` folds all of
//! it into the one `Theme` the UI paints with.
use serde::{Deserialize, Serialize};

use super::find_theme;
use super::theme::{contrast, Rgba, Theme};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Always `Settings::theme`.
    #[default]
    Manual,
    /// Follow Windows' light/dark app setting: `light_theme` or `dark_theme`.
    System,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backdrop {
    #[default]
    Solid,
    /// Windows 11 Mica (desktop wallpaper color shows through, subtly).
    Mica,
    /// Windows 11 Mica Alt (stronger tint, tabbed-window style).
    MicaAlt,
    /// Blurred transparency (acrylic-like).
    Blur,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TitleBar {
    /// Own title bar: window buttons, search in the middle.
    #[default]
    Custom,
    System,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContentStyle {
    /// File list on a raised, rounded card next to the sidebar.
    #[default]
    Card,
    Flat,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FavoritesStyle {
    /// Colored icon tiles in a grid.
    #[default]
    Tiles,
    List,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub mode: Mode,
    pub light_theme: String,
    pub dark_theme: String,
    /// Replaces the theme's accent (and derived colors) when set.
    pub accent: Option<Rgba>,
    pub backdrop: Backdrop,
    /// Opacity of the window surfaces over a non-solid backdrop, 0.4–1.0.
    pub surface_opacity: f32,
    pub title_bar: TitleBar,
    pub content_style: ContentStyle,
    pub favorites_style: FavoritesStyle,
    /// Selection color derived from the accent instead of the theme's `selection`.
    pub selection_from_accent: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Appearance {
            mode: Mode::Manual,
            light_theme: "Dzień".into(),
            dark_theme: "Noc".into(),
            accent: None,
            backdrop: Backdrop::Solid,
            surface_opacity: 0.82,
            title_bar: TitleBar::Custom,
            content_style: ContentStyle::Card,
            favorites_style: FavoritesStyle::Tiles,
            selection_from_accent: true,
        }
    }
}

/// Accent presets shown as color dots (Polish names).
pub const ACCENTS: [(&str, u32); 10] = [
    ("Pomarańcz", 0xe8743bff),
    ("Bursztyn", 0xd9a03aff),
    ("Zieleń", 0x3fae6aff),
    ("Morski", 0x26a69aff),
    ("Błękit", 0x3b8eeaff),
    ("Indygo", 0x6c6fe0ff),
    ("Fiolet", 0x9b5de5ff),
    ("Róż", 0xe0559aff),
    ("Czerwień", 0xe0524fff),
    ("Grafit", 0x8a93a3ff),
];

/// Mix `a` toward `b` by `t` (0..1), opaque result.
pub fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    let ch = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u32;
    Rgba((ch(a.r(), b.r()) << 24) | (ch(a.g(), b.g()) << 16) | (ch(a.b(), b.b()) << 8) | 0xff)
}

fn with_alpha(c: Rgba, a: u8) -> Rgba {
    Rgba((c.0 & 0xffff_ff00) | a as u32)
}

/// Black-ish or white text, whichever reads better on `bg`.
pub fn readable_on(bg: Rgba) -> Rgba {
    let dark = Rgba(0x111418ff);
    let light = Rgba(0xffffffff);
    if contrast(dark, bg) >= contrast(light, bg) { dark } else { light }
}

/// The theme the UI paints with: mode → base theme, then accent, selection and backdrop applied.
pub fn effective_theme(themes: &[Theme], manual_theme: &str, a: &Appearance, system_dark: bool) -> Theme {
    let name = match a.mode {
        Mode::Manual => manual_theme,
        Mode::System if system_dark => &a.dark_theme,
        Mode::System => &a.light_theme,
    };
    let mut t = find_theme(themes, name).clone();
    let c = &mut t.colors;
    if let Some(acc) = a.accent {
        c.accent = with_alpha(acc, 0xff);
        c.accent_text = readable_on(c.accent);
    }
    if a.selection_from_accent {
        c.selection = mix(c.bg, c.accent, 0.22);
    }
    if a.backdrop != Backdrop::Solid {
        let op = (a.surface_opacity.clamp(0.4, 1.0) * 255.0).round() as u8;
        c.bg = with_alpha(c.bg, op);
        c.sidebar = with_alpha(c.sidebar, op);
        c.bg_elevated = with_alpha(c.bg_elevated, op.max(0xe0));
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::theme::bundled_themes;

    #[test]
    fn manual_mode_uses_the_chosen_theme() {
        let themes = bundled_themes();
        let a = Appearance::default();
        assert_eq!(effective_theme(&themes, "Grafit", &a, true).name, "Grafit");
    }

    #[test]
    fn system_mode_follows_windows() {
        let themes = bundled_themes();
        let a = Appearance { mode: Mode::System, ..Appearance::default() };
        assert_eq!(effective_theme(&themes, "Grafit", &a, true).name, "Noc");
        assert_eq!(effective_theme(&themes, "Grafit", &a, false).name, "Dzień");
    }

    #[test]
    fn accent_override_gets_readable_text() {
        let themes = bundled_themes();
        for (_, c) in ACCENTS {
            let a = Appearance { accent: Some(Rgba(c)), ..Appearance::default() };
            let t = effective_theme(&themes, "Noc", &a, true);
            assert_eq!(t.colors.accent, Rgba(c));
            assert!(contrast(t.colors.accent_text, t.colors.accent) >= 4.0, "{c:08x}");
        }
    }

    #[test]
    fn selection_from_accent_is_a_tint_between_bg_and_accent() {
        let themes = bundled_themes();
        let a = Appearance { accent: Some(Rgba(0xe8743bff)), ..Appearance::default() };
        let t = effective_theme(&themes, "Noc", &a, true);
        assert_eq!(t.colors.selection, mix(t.colors.bg, Rgba(0xe8743bff), 0.22));
        // text stays readable on the selection
        assert!(contrast(t.colors.text, t.colors.selection) >= 4.5);
    }

    #[test]
    fn selection_with_any_preset_accent_keeps_text_readable() {
        let themes = bundled_themes();
        assert_eq!(themes.len(), 15);
        for t in &themes {
            for (accent_name, c) in ACCENTS {
                let a = Appearance { accent: Some(Rgba(c)), ..Appearance::default() };
                let e = effective_theme(&themes, &t.name, &a, t.is_dark());
                assert_eq!(e.name, t.name);
                let r = contrast(e.colors.text, e.colors.selection);
                assert!(r >= 4.5, "{} + {accent_name}: text/selection contrast {r:.2} < 4.5", t.name);
            }
        }
    }

    #[test]
    fn backdrop_makes_surfaces_translucent() {
        let themes = bundled_themes();
        let solid = effective_theme(&themes, "Noc", &Appearance::default(), true);
        assert_eq!(solid.colors.bg.a(), 0xff);
        let a = Appearance { backdrop: Backdrop::Mica, surface_opacity: 0.5, ..Appearance::default() };
        let t = effective_theme(&themes, "Noc", &a, true);
        assert_eq!(t.colors.sidebar.a(), 128);
        assert_eq!(t.colors.bg.a(), 128);
        // elevated surfaces (cards, menus) stay mostly opaque for legibility
        assert!(t.colors.bg_elevated.a() >= 0xe0);
    }

    #[test]
    fn mix_endpoints_and_readable_on() {
        assert_eq!(mix(Rgba(0x000000ff), Rgba(0xffffffff), 0.0), Rgba(0x000000ff));
        assert_eq!(mix(Rgba(0x000000ff), Rgba(0xffffffff), 1.0), Rgba(0xffffffff));
        assert_eq!(mix(Rgba(0x000000ff), Rgba(0xffffffff), 0.5), Rgba(0x808080ff));
        assert_eq!(readable_on(Rgba(0xffffffff)).luminance() < 0.1, true);
        assert_eq!(readable_on(Rgba(0x101010ff)).luminance() > 0.9, true);
    }

    #[test]
    fn bundled_dark_and_light_are_classified() {
        let themes = bundled_themes();
        let get = |n: &str| themes.iter().find(|t| t.name == n).unwrap().is_dark();
        assert!(get("Noc") && get("Grafit") && !get("Dzień"));
    }

    #[test]
    fn old_settings_files_get_defaults() {
        let a: Appearance = toml::from_str("").unwrap();
        assert_eq!(a, Appearance::default());
        let a: Appearance = toml::from_str("backdrop = \"mica\"\naccent = \"#e8743b\"").unwrap();
        assert_eq!(a.backdrop, Backdrop::Mica);
        assert_eq!(a.accent, Some(Rgba(0xe8743bff)));
    }
}
