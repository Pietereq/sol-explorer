//! Theme tokens: the only place that turns theme values into GPUI colors/sizes.
use ek_core::settings::{Backdrop, Density, Rgba as CoreRgba, Settings, Theme, effective_theme};
use gpui::{App, Global, Hsla, Pixels, SharedString, WindowAppearance, WindowBackgroundAppearance, px, rgba};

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
}

impl Global for Tokens {}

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
        }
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
