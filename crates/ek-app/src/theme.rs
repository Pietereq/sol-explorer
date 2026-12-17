//! Theme tokens: the only place that turns theme values into GPUI colors/sizes.
use ek_core::settings::{Backdrop, Density, Rgba as CoreRgba, Settings, Theme, effective_theme, glass_highlight};
use gpui::{App, BoxShadow, FontWeight, Global, Hsla, Styled, Pixels, SharedString, WindowAppearance, WindowBackgroundAppearance, px, rgba};

#[derive(Clone)]
pub struct Tokens {
    pub bg: Hsla,
    pub bg_elevated: Hsla,
    pub sidebar: Hsla,
    pub text: Hsla,
    pub text_muted: Hsla,
    pub accent: Hsla,
    pub accent_text: Hsla,
    pub border: Hsla,
    pub selection: Hsla,
    pub hover: Hsla,
    pub danger: Hsla,
    pub tint: Option<Hsla>,
    pub radius: Pixels,
    pub spacing: Pixels,
    pub font_size: Pixels,
    pub row_height: Pixels,
    pub font_family: SharedString,
    /// The active theme has a dark background.
    pub dark: bool,
    /// Liquid-Glass look: rim highlight on raised surfaces, softer and larger shadows.
    pub glass: bool,
    /// Edge color of raised surfaces (cards, menus, buttons): a light rim for glass themes,
    /// `border` otherwise.
    pub highlight: Hsla,
    /// UI font weight from the theme, if it sets one.
    pub font_weight: Option<FontWeight>,
    /// `Layout::animations`: smooth transitions on; off = everything instant.
    pub animations: bool,
}

impl Global for Tokens {}

/// How far a surface floats above the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Elevation {
    /// Cards, active tab, search box.
    Low,
    /// Panels, toasts.
    Mid,
    /// Menus, dialogs.
    High,
}

/// Edge + shadow of a raised surface from the theme: glass rim and soft shadows for glass
/// themes, the plain border and stock shadow otherwise. Call after `border_1()`.
pub trait Raised: Styled + Sized {
    fn raised(self, t: &Tokens, level: Elevation) -> Self {
        let s = self.border_color(t.highlight);
        if t.glass {
            return s.shadow(t.glass_shadows(level));
        }
        match level {
            Elevation::Low => s.shadow_sm(),
            Elevation::Mid => s.shadow_md(),
            Elevation::High => s.shadow_lg(),
        }
    }
}

impl<E: Styled> Raised for E {}

fn c(x: CoreRgba) -> Hsla {
    rgba(x.0).into()
}

impl Tokens {
    pub fn from_theme(t: &Theme, density: Density) -> Self {
        let k = &t.colors;
        Tokens {
            bg: c(k.bg),
            bg_elevated: c(k.bg_elevated),
            sidebar: c(k.sidebar),
            text: c(k.text),
            text_muted: c(k.text_muted),
            accent: c(k.accent),
            accent_text: c(k.accent_text),
            border: c(k.border),
            selection: c(k.selection),
            hover: c(k.hover),
            danger: c(k.danger),
            tint: t.background_tint.map(c),
            radius: px(t.radius),
            spacing: px(t.spacing),
            font_size: px(t.font_size),
            row_height: px(density.row_height(t.row_height)),
            font_family: t.font_family.clone().into(),
            dark: t.is_dark(),
            glass: t.glass,
            highlight: c(glass_highlight(t)),
            font_weight: t.font_weight.map(|w| FontWeight(w as f32)),
            animations: true,
        }
    }

    /// Shadows of a raised surface. Glass: a soft wide drop shadow plus a 1px light inner rim
    /// at the top (the Liquid-Glass highlight); otherwise empty (callers keep the stock
    /// `shadow_sm/md/lg`).
    pub fn glass_shadows(&self, level: Elevation) -> Vec<BoxShadow> {
        if !self.glass {
            return Vec::new();
        }
        let (y, blur, a) = match level {
            Elevation::Low => (2., 8., 0.10),
            Elevation::Mid => (6., 18., 0.16),
            Elevation::High => (12., 32., 0.22),
        };
        let a = if self.dark { a * 2.2 } else { a };
        vec![
            BoxShadow::new(px(0.), px(y), gpui::black().opacity(a)).blur_radius(px(blur)),
            BoxShadow::new(px(0.), px(1.), self.highlight).inset(),
        ]
    }

    /// Half spacing, for tight paddings.
    pub fn sp_half(&self) -> Pixels {
        self.spacing / 2.
    }
}

/// Tokens for the current settings, with light/dark mode, accent and backdrop applied.
pub fn resolve(settings: &Settings, themes: &[Theme], system_dark: bool) -> Tokens {
    let t = effective_theme(themes, &settings.theme, &settings.appearance, system_dark);
    let mut tok = Tokens::from_theme(&t, settings.layout.density);
    tok.dark = t.is_dark();
    tok.animations = settings.layout.animations;
    tok
}

pub fn is_dark(a: WindowAppearance) -> bool {
    matches!(a, WindowAppearance::Dark | WindowAppearance::VibrantDark)
}

pub fn backdrop(b: Backdrop) -> WindowBackgroundAppearance {
    match b {
        Backdrop::Solid => WindowBackgroundAppearance::Opaque,
        Backdrop::Mica => WindowBackgroundAppearance::MicaBackdrop,
        Backdrop::MicaAlt => WindowBackgroundAppearance::MicaAltBackdrop,
        Backdrop::Blur => WindowBackgroundAppearance::Blurred,
    }
}

pub fn tokens(cx: &App) -> &Tokens {
    cx.global::<Tokens>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ek_core::settings::bundled_themes;

    fn tokens_for(name: &str) -> Tokens {
        let t = bundled_themes().into_iter().find(|t| t.name == name).unwrap();
        Tokens::from_theme(&t, Density::Normal)
    }

    #[test]
    fn glass_tokens_come_from_the_theme() {
        let noc = tokens_for("Noc");
        assert!(!noc.glass);
        assert_eq!(noc.highlight, noc.border);
        assert!(noc.glass_shadows(Elevation::High).is_empty());
        for n in ["Szkło", "Szkło nocą"] {
            let g = tokens_for(n);
            assert!(g.glass, "{n}");
            assert_ne!(g.highlight, g.border, "{n}: rim differs from the border");
            assert!(g.highlight.a > 0.0 && g.highlight.a < 1.0, "{n}: translucent rim");
            let sh = g.glass_shadows(Elevation::Mid);
            assert_eq!(sh.len(), 2);
            assert!(sh.iter().any(|s| s.inset && s.color == g.highlight), "{n}: inner top highlight");
            assert!(sh.iter().any(|s| !s.inset && s.blur_radius > px(0.)), "{n}: soft drop shadow");
        }
        // higher surfaces cast bigger shadows
        let g = tokens_for("Szkło");
        let blur = |l| g.glass_shadows(l)[0].blur_radius;
        assert!(blur(Elevation::Low) < blur(Elevation::Mid) && blur(Elevation::Mid) < blur(Elevation::High));
    }

    #[test]
    fn animations_follow_the_layout_setting() {
        let themes = bundled_themes();
        let mut s = Settings::default();
        assert!(resolve(&s, &themes, true).animations);
        s.layout.animations = false;
        assert!(!resolve(&s, &themes, true).animations);
    }
}
