//! Themes: color tokens, metrics and fonts. Every UI element reads its look from here,
//! so a theme change repaints live without a restart.

use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::appearance::Backdrop;

/// A color packed as `0xRRGGBBAA` (same layout as GPUI's `rgba(u32)`).
/// In TOML it is written as `"#rrggbb"` or `"#rrggbbaa"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgba(pub u32);

/// Error for a color string that is not `#rrggbb` / `#rrggbbaa`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColorParseError(pub String);

impl fmt::Display for ColorParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid color {:?}: expected \"#rrggbb\" or \"#rrggbbaa\"",
            self.0
        )
    }
}

impl std::error::Error for ColorParseError {}

impl Rgba {
    /// Parses `"#rrggbb"` (opaque) or `"#rrggbbaa"`. Hex digits are case-insensitive.
    pub fn parse(s: &str) -> Result<Rgba, ColorParseError> {
        let err = || ColorParseError(s.to_string());
        let hex = s.trim().strip_prefix('#').ok_or_else(err)?;
        if !(hex.len() == 6 || hex.len() == 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(err());
        }
        let v = u32::from_str_radix(hex, 16).map_err(|_| err())?;
        Ok(Rgba(if hex.len() == 6 { (v << 8) | 0xff } else { v }))
    }

    pub fn r(self) -> u8 {
        (self.0 >> 24) as u8
    }
    pub fn g(self) -> u8 {
        (self.0 >> 16) as u8
    }
    pub fn b(self) -> u8 {
        (self.0 >> 8) as u8
    }
    pub fn a(self) -> u8 {
        self.0 as u8
    }

    /// WCAG relative luminance of the color's RGB (alpha ignored).
    pub fn luminance(self) -> f32 {
        fn ch(c: u8) -> f32 {
            let c = c as f32 / 255.0;
            if c <= 0.039_28 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * ch(self.r()) + 0.7152 * ch(self.g()) + 0.0722 * ch(self.b())
    }
}

/// WCAG contrast ratio (1..=21) between two colors; alpha is ignored.
/// Used by tests for bundled themes and by the theme editor to warn about unreadable text.
pub fn contrast(a: Rgba, b: Rgba) -> f32 {
    let (la, lb) = (a.luminance(), b.luminance());
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

impl fmt::Display for Rgba {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.a() == 0xff {
            write!(f, "#{:06x}", self.0 >> 8)
        } else {
            write!(f, "#{:08x}", self.0)
        }
    }
}

impl FromStr for Rgba {
    type Err = ColorParseError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Rgba::parse(s)
    }
}

impl Serialize for Rgba {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Rgba {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Rgba::parse(&s).map_err(serde::de::Error::custom)
    }
}

/// Color tokens. Missing keys in a theme file fall back to Noc's values.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Colors {
    /// Main file list background.
    pub bg: Rgba,
    /// Popovers, menus, dialogs, path bar.
    pub bg_elevated: Rgba,
    pub sidebar: Rgba,
    pub text: Rgba,
    pub text_muted: Rgba,
    pub accent: Rgba,
    /// Text drawn on top of `accent`.
    pub accent_text: Rgba,
    pub border: Rgba,
    /// Selected row background (text stays `text`).
    pub selection: Rgba,
    pub hover: Rgba,
    pub danger: Rgba,
}

impl Default for Colors {
    /// Noc palette. Must match `assets/themes/noc.toml` (checked by `default_theme_is_noc`).
    fn default() -> Self {
        Colors {
            bg: Rgba(0x13161cff),
            bg_elevated: Rgba(0x1b1f27ff),
            sidebar: Rgba(0x0f1217ff),
            text: Rgba(0xe2e6edff),
            text_muted: Rgba(0x8b94a3ff),
            accent: Rgba(0x5aa2f7ff),
            accent_text: Rgba(0x0b1018ff),
            border: Rgba(0x262c37ff),
            selection: Rgba(0x213552ff),
            hover: Rgba(0x1c212aff),
            danger: Rgba(0xef6f6cff),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    pub name: String,
    pub colors: Colors,
    /// Corner radius in px.
    pub radius: f32,
    /// Base spacing unit in px.
    pub spacing: f32,
    pub font_family: String,
    pub font_size: f32,
    /// File list row height in px at `Density::Normal`.
    pub row_height: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background_image: Option<PathBuf>,
    /// Color laid over the background (image or `bg`); alpha controls strength.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background_tint: Option<Rgba>,
    /// Window backdrop this theme is designed for; applied when the theme is picked in the gallery.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backdrop: Option<Backdrop>,
    /// Suggested surface opacity (0.4–1.0) to go with `backdrop`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface_opacity: Option<f32>,
    /// Liquid-Glass look: light rim highlight on cards, menus and buttons, softer shadows.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub glass: bool,
    /// UI font weight (100–900); `None` = the font's regular weight.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_weight: Option<u16>,
}

impl Default for Theme {
    fn default() -> Self {
        Theme {
            name: DEFAULT_THEME.to_string(),
            colors: Colors::default(),
            radius: 6.0,
            spacing: 8.0,
            font_family: "Segoe UI".to_string(),
            font_size: 13.0,
            row_height: 28.0,
            background_image: None,
            background_tint: None,
            backdrop: None,
            surface_opacity: None,
            glass: false,
            font_weight: None,
        }
    }
}

impl Theme {
    /// Clamps metrics to usable ranges and fills an empty name, so a hand-edited theme
    /// can never make the UI unusable.
    /// Dark theme = dark background (used to group themes and pick light/dark lists).
    pub fn is_dark(&self) -> bool {
        self.colors.bg.luminance() < 0.2
    }

    pub fn sanitize(&mut self, fallback_name: &str) {
        if self.name.trim().is_empty() {
            self.name = fallback_name.to_string();
        }
        self.name = self.name.trim().to_string();
        let d = Theme::default();
        self.radius = clamp_or(self.radius, 0.0, 32.0, d.radius);
        self.spacing = clamp_or(self.spacing, 0.0, 32.0, d.spacing);
        self.font_size = clamp_or(self.font_size, 8.0, 40.0, d.font_size);
        self.row_height = clamp_or(self.row_height, 16.0, 80.0, d.row_height);
        if self.font_family.trim().is_empty() {
            self.font_family = d.font_family;
        }
        self.surface_opacity = self.surface_opacity.filter(|v| v.is_finite()).map(|v| v.clamp(0.4, 1.0));
        self.font_weight = self.font_weight.map(|w| w.clamp(100, 900));
    }
}

pub(crate) fn clamp_or(v: f32, min: f32, max: f32, default: f32) -> f32 {
    if v.is_finite() {
        v.clamp(min, max)
    } else {
        default
    }
}

pub const DEFAULT_THEME: &str = "Noc";

/// Bundled themes as `(file name, TOML source)`, in display order. Noc is the default.
/// Order: Noc, Dzień, Grafit, then the other dark themes, then the other light ones.
pub const BUNDLED: [(&str, &str); 23] = [
    ("noc.toml", include_str!("../../assets/themes/noc.toml")),
    ("dzien.toml", include_str!("../../assets/themes/dzien.toml")),
    ("grafit.toml", include_str!("../../assets/themes/grafit.toml")),
    ("atrament.toml", include_str!("../../assets/themes/atrament.toml")),
    ("fiord.toml", include_str!("../../assets/themes/fiord.toml")),
    ("las.toml", include_str!("../../assets/themes/las.toml")),
    ("sliwka.toml", include_str!("../../assets/themes/sliwka.toml")),
    ("kawa.toml", include_str!("../../assets/themes/kawa.toml")),
    ("glebia.toml", include_str!("../../assets/themes/glebia.toml")),
    ("kontrast.toml", include_str!("../../assets/themes/kontrast.toml")),
    ("szklo_noca.toml", include_str!("../../assets/themes/szklo_noca.toml")),
    ("oled_neon.toml", include_str!("../../assets/themes/oled_neon.toml")),
    ("oled_grafit.toml", include_str!("../../assets/themes/oled_grafit.toml")),
    ("aurora.toml", include_str!("../../assets/themes/aurora.toml")),
    ("polnoc.toml", include_str!("../../assets/themes/polnoc.toml")),
    ("brzoskwinia.toml", include_str!("../../assets/themes/brzoskwinia.toml")),
    ("papier.toml", include_str!("../../assets/themes/papier.toml")),
    ("mgla.toml", include_str!("../../assets/themes/mgla.toml")),
    ("szalwia.toml", include_str!("../../assets/themes/szalwia.toml")),
    ("lawenda.toml", include_str!("../../assets/themes/lawenda.toml")),
    ("szklo.toml", include_str!("../../assets/themes/szklo.toml")),
    ("sakura.toml", include_str!("../../assets/themes/sakura.toml")),
    ("pustynia.toml", include_str!("../../assets/themes/pustynia.toml")),
];

/// Parses a theme file; `fallback_name` (usually the file stem) is used when `name` is absent.
pub fn parse_theme(src: &str, fallback_name: &str) -> Result<Theme, toml::de::Error> {
    #[derive(Deserialize)]
    struct NameOnly {
        name: Option<String>,
    }
    let mut t: Theme = toml::from_str(src)?;
    // `Theme::default()` carries the name "Noc"; a file without `name` must not claim it.
    let named: NameOnly = toml::from_str(src)?;
    if named.name.is_none() {
        t.name = fallback_name.to_string();
    }
    t.sanitize(fallback_name);
    Ok(t)
}

/// The themes compiled into the binary. A bundled file that fails to parse (a build bug,
/// caught by tests) is replaced by the default theme so this never fails at runtime.
pub fn bundled_themes() -> Vec<Theme> {
    BUNDLED
        .iter()
        .map(|(file, src)| {
            let stem = file.trim_end_matches(".toml");
            parse_theme(src, stem).unwrap_or_default()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_parse() {
        assert_eq!(Rgba::parse("#ff8800"), Ok(Rgba(0xff8800ff)));
        assert_eq!(Rgba::parse("#12345678"), Ok(Rgba(0x12345678)));
        assert_eq!(Rgba::parse("#ABCDEF"), Ok(Rgba(0xabcdefff)));
        assert!(Rgba::parse("red").is_err());
        assert!(Rgba::parse("#12345").is_err());
        assert!(Rgba::parse("#gg0000").is_err());
        assert!(Rgba::parse("ff8800").is_err());
        assert!(Rgba::parse("#+f8800").is_err());
        // Display round-trips (alpha omitted when opaque).
        assert_eq!(Rgba(0xff8800ff).to_string(), "#ff8800");
        assert_eq!(Rgba(0x12345678).to_string(), "#12345678");
    }

    #[test]
    fn bundled_themes_parse() {
        let themes = bundled_themes();
        let names: Vec<&str> = themes.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Noc",
                "Dzień",
                "Grafit",
                "Atrament",
                "Fiord",
                "Las",
                "Śliwka",
                "Kawa",
                "Głębia",
                "Kontrast",
                "Szkło nocą",
                "OLED Neon",
                "OLED Grafit",
                "Aurora",
                "Północ",
                "Brzoskwinia",
                "Papier",
                "Mgła",
                "Szałwia",
                "Lawenda",
                "Szkło",
                "Sakura",
                "Pustynia",
            ]
        );
        // Each bundled file parses on its own, strictly (no field silently defaulted).
        for (file, src) in BUNDLED {
            let t: Theme = toml::from_str(src).unwrap_or_else(|e| panic!("{file}: {e}"));
            let table: toml::Table = toml::from_str(src).unwrap();
            let colors = table["colors"].as_table().unwrap();
            for key in [
                "bg",
                "bg_elevated",
                "sidebar",
                "text",
                "text_muted",
                "accent",
                "accent_text",
                "border",
                "selection",
                "hover",
                "danger",
            ] {
                assert!(colors.contains_key(key), "{file} missing colors.{key}");
            }
            assert!(t.font_size > 0.0 && t.row_height > 0.0);
        }
    }

    #[test]
    fn default_theme_is_noc() {
        let noc = bundled_themes().into_iter().next().unwrap();
        assert_eq!(noc, Theme::default());
    }

    #[test]
    fn bundled_themes_have_readable_contrast() {
        for t in bundled_themes() {
            let c = &t.colors;
            for (bg_name, bg) in [
                ("bg", c.bg),
                ("bg_elevated", c.bg_elevated),
                ("sidebar", c.sidebar),
            ] {
                let r = contrast(c.text, bg);
                assert!(r >= 4.5, "{}: text/{bg_name} contrast {r:.2} < 4.5", t.name);
                let r = contrast(c.text_muted, bg);
                assert!(
                    r >= 3.0,
                    "{}: text_muted/{bg_name} contrast {r:.2} < 3",
                    t.name
                );
            }
            let r = contrast(c.text, c.selection);
            assert!(r >= 4.5, "{}: text/selection contrast {r:.2} < 4.5", t.name);
            let r = contrast(c.text, c.hover);
            assert!(r >= 4.5, "{}: text/hover contrast {r:.2} < 4.5", t.name);
            let r = contrast(c.accent_text, c.accent);
            assert!(
                r >= 4.5,
                "{}: accent_text/accent contrast {r:.2} < 4.5",
                t.name
            );
            let r = contrast(c.danger, c.bg);
            assert!(r >= 3.0, "{}: danger/bg contrast {r:.2} < 3", t.name);
        }
    }

    #[test]
    fn bundled_theme_names_unique_and_kinds() {
        let themes = bundled_themes();
        assert_eq!(themes.len(), 23);
        let names: std::collections::HashSet<&str> =
            themes.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names.len(), 23, "duplicate theme names");
        let dark = [
            "Noc", "Grafit", "Atrament", "Fiord", "Las", "Śliwka", "Kawa", "Głębia", "Kontrast",
            "Szkło nocą", "OLED Neon", "OLED Grafit", "Aurora", "Północ",
        ];
        let light = [
            "Dzień", "Brzoskwinia", "Papier", "Mgła", "Szałwia", "Lawenda", "Szkło", "Sakura",
            "Pustynia",
        ];
        for n in dark {
            let t = themes.iter().find(|t| t.name == n).unwrap_or_else(|| panic!("{n} missing"));
            assert!(t.is_dark(), "{n} should be dark");
        }
        for n in light {
            let t = themes.iter().find(|t| t.name == n).unwrap_or_else(|| panic!("{n} missing"));
            assert!(!t.is_dark(), "{n} should be light");
        }
        // File names are ASCII lowercase.
        for (file, _) in BUNDLED {
            assert!(
                file.bytes().all(|b| b.is_ascii_lowercase() || b == b'.' || b == b'_'),
                "{file}"
            );
        }
    }

    fn bundled(name: &str) -> Theme {
        bundled_themes().into_iter().find(|t| t.name == name).unwrap_or_else(|| panic!("{name} missing"))
    }

    #[test]
    fn glass_themes_suggest_blur_and_round_corners() {
        for n in ["Szkło", "Szkło nocą"] {
            let t = bundled(n);
            assert!(t.glass, "{n} should be glass");
            assert_eq!(t.backdrop, Some(Backdrop::Blur), "{n}");
            let o = t.surface_opacity.expect("glass theme suggests an opacity");
            assert!((0.4..=1.0).contains(&o), "{n}: {o}");
            assert!(t.radius >= 12.0, "{n}: radius {}", t.radius);
        }
        assert!(!bundled("Szkło").is_dark());
        assert!(bundled("Szkło nocą").is_dark());
        // The classic themes stay as they were.
        let noc = bundled("Noc");
        assert!(!noc.glass && noc.backdrop.is_none() && noc.surface_opacity.is_none());
        assert_eq!(bundled("Aurora").backdrop, Some(Backdrop::Mica));
    }

    #[test]
    fn oled_themes_are_pure_black() {
        for n in ["OLED Neon", "OLED Grafit"] {
            let t = bundled(n);
            assert_eq!(t.colors.bg, Rgba(0x000000ff), "{n} bg");
            assert_eq!(t.colors.sidebar, Rgba(0x000000ff), "{n} sidebar");
            assert!(!t.glass);
            assert!(t.backdrop.is_none() || t.backdrop == Some(Backdrop::Solid), "{n}: OLED needs an opaque window");
        }
    }

    #[test]
    fn old_theme_files_load_without_new_fields() {
        let src = "name = \"Stary\"\nradius = 4.0\n[colors]\nbg = \"#101010\"\n";
        let t = parse_theme(src, "stary").unwrap();
        assert_eq!(t.name, "Stary");
        assert_eq!((t.backdrop, t.surface_opacity, t.glass, t.font_weight), (None, None, false, None));
        // Writing it back does not add the new keys.
        let out = toml::to_string(&t).unwrap();
        for key in ["backdrop", "surface_opacity", "glass", "font_weight"] {
            assert!(!out.contains(key), "{key} written for a theme without it:\n{out}");
        }
    }

    #[test]
    fn new_theme_fields_parse_and_clamp() {
        let src = "backdrop = \"mica_alt\"\nsurface_opacity = 3.0\nglass = true\nfont_weight = 2000\n";
        let t = parse_theme(src, "x").unwrap();
        assert_eq!(t.backdrop, Some(Backdrop::MicaAlt));
        assert_eq!(t.surface_opacity, Some(1.0));
        assert!(t.glass);
        assert_eq!(t.font_weight, Some(900));
        let t = parse_theme("surface_opacity = nan\n", "x").unwrap();
        assert_eq!(t.surface_opacity, None);
        // round-trip keeps them
        let back = parse_theme(&toml::to_string(&t).unwrap(), "x").unwrap();
        assert_eq!(back, t);
    }

    #[test]
    fn contrast_extremes() {
        let r = contrast(Rgba(0x000000ff), Rgba(0xffffffff));
        assert!((r - 21.0).abs() < 0.01, "{r}");
        assert!((contrast(Rgba(0x777777ff), Rgba(0x777777ff)) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn sanitize_clamps_nonsense() {
        let mut t = Theme {
            font_size: 0.0,
            row_height: -3.0,
            radius: 500.0,
            ..Theme::default()
        };
        t.name = "  ".into();
        t.sanitize("fallback");
        assert!(t.font_size >= 8.0 && t.row_height >= 16.0 && t.radius <= 32.0);
        assert_eq!(t.name, "fallback");
    }
}
