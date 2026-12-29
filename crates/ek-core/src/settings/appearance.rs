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

/// Accent presets shown as color dots, with Polish and English names.
pub const ACCENTS: [((&str, &str), u32); 10] = [
    (("Pomarańcz", "Orange"), 0xe8743bff),
    (("Bursztyn", "Amber"), 0xd9a03aff),
    (("Zieleń", "Green"), 0x3fae6aff),
    (("Morski", "Teal"), 0x26a69aff),
    (("Błękit", "Blue"), 0x3b8eeaff),
    (("Indygo", "Indigo"), 0x6c6fe0ff),
    (("Fiolet", "Purple"), 0x9b5de5ff),
    (("Róż", "Pink"), 0xe0559aff),
    (("Czerwień", "Red"), 0xe0524fff),
    (("Grafit", "Graphite"), 0x8a93a3ff),
];

/// A theme's name as shown. The built-in ones are known by their Polish names in files
/// and settings; an English interface translates them on screen only.
pub fn theme_label(name: &str) -> String {
    if !crate::i18n::english() {
        return name.to_string();
    }
    let (base, copy) = match name.find(" (moja") {
        Some(i) => name.split_at(i),
        None => (name, ""),
    };
    let base = match base {
        "Atrament" => "Ink",
        "Brzoskwinia" => "Peach",
        "Dzień" => "Day",
        "Fiord" => "Fjord",
        "Głębia" => "Depth",
        "Grafit" => "Graphite",
        "Kawa" => "Coffee",
        "Kontrast" => "Contrast",
        "Las" => "Forest",
        "Lawenda" => "Lavender",
        "Mgła" => "Fog",
        "Noc" => "Night",
        "OLED Grafit" => "OLED Graphite",
        "Papier" => "Paper",
        "Północ" => "Midnight",
        "Pustynia" => "Desert",
        "Śliwka" => "Plum",
        "Szałwia" => "Sage",
        "Szkło" => "Glass",
        "Szkło nocą" => "Glass at night",
        other => other,
    };
    format!("{base}{}", copy.replace("(moja", "(mine"))
}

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

/// The three "Tryb" cards of the settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModeChoice {
    Light,
    Dark,
    System,
}

/// Which mode card is active; `manual_is_dark` = the manual theme has a dark background.
pub fn mode_choice(a: &Appearance, manual_is_dark: bool) -> ModeChoice {
    match a.mode {
        Mode::System => ModeChoice::System,
        Mode::Manual if manual_is_dark => ModeChoice::Dark,
        Mode::Manual => ModeChoice::Light,
    }
}

/// Light/Dark = manual mode showing the remembered light/dark theme; System = follow Windows
/// (the manual theme is kept for a later switch back).
pub fn set_mode_choice(theme: &mut String, a: &mut Appearance, c: ModeChoice) {
    match c {
        ModeChoice::Light => {
            a.mode = Mode::Manual;
            *theme = a.light_theme.clone();
        }
        ModeChoice::Dark => {
            a.mode = Mode::Manual;
            *theme = a.dark_theme.clone();
        }
        ModeChoice::System => a.mode = Mode::System,
    }
}

/// A click in the theme gallery: it becomes the light or dark choice (by `is_dark`), and in
/// manual mode it is also shown right away.
pub fn pick_theme(theme: &mut String, a: &mut Appearance, name: &str, is_dark: bool) {
    if is_dark {
        a.dark_theme = name.to_string();
    } else {
        a.light_theme = name.to_string();
    }
    if a.mode == Mode::Manual {
        *theme = name.to_string();
    }
}

/// Gallery click with the theme's suggested window look: like `pick_theme`, and when the theme
/// is shown right away (manual mode) its `backdrop`/`surface_opacity` go into `a`. A theme
/// without a suggestion keeps the user's backdrop, unless that backdrop only came from the
/// previously shown theme (Szkło → Noc goes back to solid; a Mica the user chose stays).
pub fn pick_gallery_theme(themes: &[Theme], theme: &mut String, a: &mut Appearance, name: &str) {
    let next = find_theme(themes, name);
    let prev = find_theme(themes, theme).clone();
    pick_theme(theme, a, &next.name, next.is_dark());
    if a.mode != Mode::Manual {
        return;
    }
    match next.backdrop {
        Some(b) => {
            a.backdrop = b;
            if let Some(o) = next.surface_opacity {
                a.surface_opacity = o.clamp(0.4, 1.0);
            }
        }
        None if prev.backdrop == Some(a.backdrop) && prev.name != next.name => a.backdrop = Backdrop::Solid,
        None => {}
    }
}

const WHITE: u32 = 0xffffff00;

/// Rim color for cards, menus and buttons: a translucent white edge (Liquid Glass) for glass
/// themes, the plain border otherwise.
pub fn glass_highlight(t: &Theme) -> Rgba {
    if !t.glass {
        return t.colors.border;
    }
    Rgba(WHITE | if t.is_dark() { 0x2e } else { 0xc0 })
}

/// Whether a gallery card gets the "chosen" ring: the manual theme, or in system mode the
/// light/dark choice of its group.
pub fn theme_is_picked(theme: &str, a: &Appearance, name: &str, is_dark: bool) -> bool {
    match a.mode {
        Mode::Manual => theme == name,
        Mode::System if is_dark => a.dark_theme == name,
        Mode::System => a.light_theme == name,
    }
}

/// Name of the theme the window is based on right now (before accent/backdrop).
pub fn base_theme_name<'a>(theme: &'a str, a: &'a Appearance, system_dark: bool) -> &'a str {
    match a.mode {
        Mode::Manual => theme,
        Mode::System if system_dark => &a.dark_theme,
        Mode::System => &a.light_theme,
    }
}

/// Replaces the theme the window is based on right now (e.g. with an edited user copy).
pub fn set_base_theme(theme: &mut String, a: &mut Appearance, system_dark: bool, name: &str) {
    match a.mode {
        Mode::Manual => *theme = name.to_string(),
        Mode::System if system_dark => a.dark_theme = name.to_string(),
        Mode::System => a.light_theme = name.to_string(),
    }
}

/// Which accent dot is selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccentChoice {
    /// No override: the theme's own accent.
    FromTheme,
    /// Index into `ACCENTS`.
    Preset(usize),
    Custom(Rgba),
}

pub fn accent_choice(accent: Option<Rgba>) -> AccentChoice {
    let Some(c) = accent else { return AccentChoice::FromTheme };
    let rgb = c.0 | 0xff;
    match ACCENTS.iter().position(|&(_, p)| p | 0xff == rgb) {
        Some(i) => AccentChoice::Preset(i),
        None => AccentChoice::Custom(c),
    }
}

pub const OPACITY_MIN: i32 = 40;
pub const OPACITY_MAX: i32 = 100;

/// Surface opacity as a whole percent, clamped; non-finite → the default.
pub fn opacity_percent(v: f32) -> i32 {
    let v = if v.is_finite() { v } else { Appearance::default().surface_opacity };
    ((v * 100.0).round() as i32).clamp(OPACITY_MIN, OPACITY_MAX)
}

/// "Krycie powierzchni" stepper: moves by `delta` percent and snaps to multiples of 5.
pub fn step_opacity(v: f32, delta: i32) -> f32 {
    let p = opacity_percent(v) + delta;
    let snapped = if delta > 0 { p - p.rem_euclid(5) } else if delta < 0 { p + (5 - p.rem_euclid(5)) % 5 } else { p };
    snapped.clamp(OPACITY_MIN, OPACITY_MAX) as f32 / 100.0
}

/// The theme the UI paints with: mode → base theme, then accent, selection and backdrop applied.
pub fn effective_theme(themes: &[Theme], manual_theme: &str, a: &Appearance, system_dark: bool) -> Theme {
    let name = base_theme_name(manual_theme, a, system_dark);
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
        // The list card stays mostly opaque; the chrome (sidebar, title bar) shows the backdrop.
        c.bg = with_alpha(c.bg, (op as f32 + (255.0 - op as f32) * 0.65).round() as u8);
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
        assert_eq!(themes.len(), 23);
        for t in &themes {
            for ((accent_name, _), c) in ACCENTS {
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
        // the file list card stays mostly opaque so text keeps its contrast (Arke-like)
        assert!(t.colors.bg.a() >= 0xd0, "bg alpha {}", t.colors.bg.a());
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

    fn manual(theme: &str) -> (String, Appearance) {
        (theme.to_string(), Appearance { light_theme: "Papier".into(), dark_theme: "Grafit".into(), ..Appearance::default() })
    }

    #[test]
    fn mode_cards_reflect_mode_and_manual_theme_darkness() {
        let (_, a) = manual("Noc");
        assert_eq!(mode_choice(&a, true), ModeChoice::Dark);
        assert_eq!(mode_choice(&a, false), ModeChoice::Light);
        let s = Appearance { mode: Mode::System, ..a };
        assert_eq!(mode_choice(&s, true), ModeChoice::System);
        assert_eq!(mode_choice(&s, false), ModeChoice::System);
    }

    #[test]
    fn choosing_a_mode_card() {
        let (mut theme, mut a) = manual("Noc");
        set_mode_choice(&mut theme, &mut a, ModeChoice::Light);
        assert_eq!((theme.as_str(), a.mode), ("Papier", Mode::Manual));
        set_mode_choice(&mut theme, &mut a, ModeChoice::Dark);
        assert_eq!((theme.as_str(), a.mode), ("Grafit", Mode::Manual));
        set_mode_choice(&mut theme, &mut a, ModeChoice::System);
        assert_eq!(a.mode, Mode::System);
        // the manual theme is kept for when the user goes back to manual
        assert_eq!(theme, "Grafit");
        set_mode_choice(&mut theme, &mut a, ModeChoice::Light);
        assert_eq!((theme.as_str(), a.mode), ("Papier", Mode::Manual));
    }

    #[test]
    fn gallery_pick_in_system_mode_sets_only_the_matching_slot() {
        let (mut theme, mut a) = manual("Noc");
        a.mode = Mode::System;
        pick_theme(&mut theme, &mut a, "Las", true);
        assert_eq!((theme.as_str(), a.dark_theme.as_str(), a.light_theme.as_str()), ("Noc", "Las", "Papier"));
        pick_theme(&mut theme, &mut a, "Mgła", false);
        assert_eq!((theme.as_str(), a.dark_theme.as_str(), a.light_theme.as_str()), ("Noc", "Las", "Mgła"));
        assert_eq!(a.mode, Mode::System);
    }

    #[test]
    fn gallery_pick_in_manual_mode_shows_the_theme_and_remembers_it_for_its_kind() {
        let (mut theme, mut a) = manual("Noc");
        pick_theme(&mut theme, &mut a, "Las", true);
        assert_eq!((theme.as_str(), a.dark_theme.as_str(), a.light_theme.as_str()), ("Las", "Las", "Papier"));
        // a light theme while dark is shown switches to it (mode card follows to "Jasny")
        pick_theme(&mut theme, &mut a, "Mgła", false);
        assert_eq!((theme.as_str(), a.dark_theme.as_str(), a.light_theme.as_str()), ("Mgła", "Las", "Mgła"));
        assert_eq!(a.mode, Mode::Manual);
    }

    #[test]
    fn gallery_marks_the_picked_themes() {
        let (theme, a) = manual("Noc");
        assert!(theme_is_picked(&theme, &a, "Noc", true));
        assert!(!theme_is_picked(&theme, &a, "Grafit", true));
        assert!(!theme_is_picked(&theme, &a, "Papier", false));
        let s = Appearance { mode: Mode::System, ..a };
        assert!(theme_is_picked(&theme, &s, "Grafit", true));
        assert!(theme_is_picked(&theme, &s, "Papier", false));
        assert!(!theme_is_picked(&theme, &s, "Noc", true));
        // same name in the wrong group is not picked
        assert!(!theme_is_picked(&theme, &s, "Grafit", false));
    }

    #[test]
    fn base_theme_follows_mode() {
        let (mut theme, mut a) = manual("Noc");
        assert_eq!(base_theme_name(&theme, &a, false), "Noc");
        set_base_theme(&mut theme, &mut a, false, "Noc (moja)");
        assert_eq!(theme, "Noc (moja)");
        a.mode = Mode::System;
        assert_eq!(base_theme_name(&theme, &a, true), "Grafit");
        assert_eq!(base_theme_name(&theme, &a, false), "Papier");
        set_base_theme(&mut theme, &mut a, true, "Grafit (moja)");
        assert_eq!((theme.as_str(), a.dark_theme.as_str()), ("Noc (moja)", "Grafit (moja)"));
        set_base_theme(&mut theme, &mut a, false, "Papier (moja)");
        assert_eq!(a.light_theme, "Papier (moja)");
    }

    #[test]
    fn accent_dot_selection() {
        assert_eq!(accent_choice(None), AccentChoice::FromTheme);
        assert_eq!(accent_choice(Some(Rgba(ACCENTS[0].1))), AccentChoice::Preset(0));
        assert_eq!(accent_choice(Some(Rgba(ACCENTS[4].1))), AccentChoice::Preset(4));
        // alpha is ignored (accent is always painted opaque)
        assert_eq!(accent_choice(Some(Rgba(ACCENTS[4].1 & 0xffff_ff00))), AccentChoice::Preset(4));
        assert_eq!(accent_choice(Some(Rgba(0x123456ff))), AccentChoice::Custom(Rgba(0x123456ff)));
    }

    #[test]
    fn opacity_stepper_clamps_and_snaps() {
        assert_eq!(step_opacity(0.80, 5), 0.85);
        assert_eq!(step_opacity(0.82, 5), 0.85);
        assert_eq!(step_opacity(0.82, -5), 0.80);
        assert_eq!(step_opacity(1.0, 5), 1.0);
        assert_eq!(step_opacity(0.4, -5), 0.4);
        assert_eq!(step_opacity(0.1, 0), 0.4);
        assert_eq!(step_opacity(7.0, 0), 1.0);
        assert_eq!(step_opacity(f32::NAN, 5), 0.85);
        assert_eq!(opacity_percent(0.85), 85);
        assert_eq!(opacity_percent(f32::NAN), 82);
    }

    #[test]
    fn gallery_pick_applies_the_themes_suggested_backdrop() {
        let themes = bundled_themes();
        let (mut theme, mut a) = manual("Noc");
        pick_gallery_theme(&themes, &mut theme, &mut a, "Szkło");
        assert_eq!(theme, "Szkło");
        assert_eq!(a.light_theme, "Szkło");
        assert_eq!(a.backdrop, Backdrop::Blur);
        let want = find_theme(&themes, "Szkło").surface_opacity.unwrap();
        assert_eq!(a.surface_opacity, want);
        // a plain theme after a glass one goes back to a solid window
        pick_gallery_theme(&themes, &mut theme, &mut a, "Noc");
        assert_eq!((theme.as_str(), a.backdrop), ("Noc", Backdrop::Solid));
        // Aurora suggests Mica
        pick_gallery_theme(&themes, &mut theme, &mut a, "Aurora");
        assert_eq!(a.backdrop, Backdrop::Mica);
    }

    #[test]
    fn gallery_pick_keeps_a_backdrop_the_user_chose() {
        let themes = bundled_themes();
        let (mut theme, mut a) = manual("Noc");
        a.backdrop = Backdrop::MicaAlt;
        a.surface_opacity = 0.6;
        pick_gallery_theme(&themes, &mut theme, &mut a, "Grafit");
        assert_eq!((theme.as_str(), a.backdrop, a.surface_opacity), ("Grafit", Backdrop::MicaAlt, 0.6));
        // re-clicking the shown glass theme after changing its backdrop by hand keeps nothing odd
        pick_gallery_theme(&themes, &mut theme, &mut a, "Szkło nocą");
        assert_eq!(a.backdrop, Backdrop::Blur);
        a.backdrop = Backdrop::Blur;
        pick_gallery_theme(&themes, &mut theme, &mut a, "Szkło nocą");
        assert_eq!(a.backdrop, Backdrop::Blur);
    }

    #[test]
    fn gallery_pick_in_system_mode_leaves_the_backdrop() {
        let themes = bundled_themes();
        let (mut theme, mut a) = manual("Noc");
        a.mode = Mode::System;
        pick_gallery_theme(&themes, &mut theme, &mut a, "Szkło");
        assert_eq!((a.light_theme.as_str(), a.backdrop), ("Szkło", Backdrop::Solid));
        assert_eq!(theme, "Noc");
    }

    #[test]
    fn glass_highlight_is_a_white_rim_only_for_glass_themes() {
        let themes = bundled_themes();
        let noc = find_theme(&themes, "Noc");
        assert_eq!(glass_highlight(noc), noc.colors.border);
        let light = glass_highlight(find_theme(&themes, "Szkło"));
        let dark = glass_highlight(find_theme(&themes, "Szkło nocą"));
        for h in [light, dark] {
            assert_eq!(h.0 & 0xffffff00, 0xffffff00, "white rim");
            assert!(h.a() > 0 && h.a() < 0xff, "translucent");
        }
        // subtle on dark, stronger on light surfaces
        assert!(dark.a() < light.a());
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
