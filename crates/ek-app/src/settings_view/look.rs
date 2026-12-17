//! Wygląd, top part (Arke-like): mode cards, theme gallery with painted previews, accent dots,
//! window backdrop and surface styles. The detailed theme editor lives in `appearance.rs`
//! under "Zaawansowane".
use super::{Click, SettingsPage, checkbox, input_box, stepper};
use crate::assets::icon;
use crate::text_input::InputEvent;
use crate::theme::{Elevation, Raised, Tokens};
use ek_core::settings::{
    self, ACCENTS, AccentChoice, Appearance, Backdrop, Colors, ContentStyle, FavoritesStyle, Mode, ModeChoice, Rgba,
    Settings, Theme, TitleBar,
};
use gpui::{AnyElement, Context, Div, Hsla, SharedString, Stateful, div, prelude::*, px, relative, rgba};

use super::appearance::parse_hex;

fn hsla(c: Rgba) -> Hsla {
    rgba(c.0).into()
}

/// Colors a theme would paint with under the user's accent/selection choices (solid backdrop).
fn preview_colors(themes: &[Theme], name: &str, a: &Appearance) -> Colors {
    let a = Appearance { mode: Mode::Manual, backdrop: Backdrop::Solid, ..a.clone() };
    settings::effective_theme(themes, name, &a, false).colors
}

/// A tiny painted window in `c`'s colors: sidebar strip with an accent pill, a header line and
/// list rows, one of them selected. Fills its parent.
fn mini_window(c: &Colors, radius: f32) -> Div {
    let line = |w: f32, color: Hsla| div().h(px(3.)).w(relative(w)).rounded_full().bg(color);
    let text = hsla(c.text);
    let muted = hsla(c.text_muted);
    let sidebar = div()
        .flex()
        .flex_col()
        .flex_none()
        .w(relative(0.3))
        .h_full()
        .gap(px(5.))
        .px(px(6.))
        .py(px(7.))
        .bg(hsla(c.sidebar))
        .border_r_1()
        .border_color(hsla(c.border))
        .child(div().h(px(6.)).w(relative(0.85)).rounded_full().bg(hsla(c.accent)))
        .child(line(0.7, muted.opacity(0.8)))
        .child(line(0.55, muted.opacity(0.8)))
        .child(line(0.65, muted.opacity(0.8)));
    let rows = [(0.62, false, true), (0.48, true, true), (0.7, false, false), (0.4, false, false)];
    let list = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .h_full()
        .gap(px(3.))
        .px(px(6.))
        .py(px(7.))
        .bg(hsla(c.bg))
        .child(div().pb(px(3.)).child(line(0.38, text.opacity(0.85))))
        .children(rows.into_iter().map(|(w, selected, folder)| {
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .h(px(10.))
                .px(px(3.))
                .rounded(px((radius / 3.).clamp(1., 3.)))
                .when(selected, |d| d.bg(hsla(c.selection)))
                .child(
                    div()
                        .size(px(5.))
                        .flex_none()
                        .rounded(px(1.))
                        .bg(if folder { hsla(c.accent).opacity(0.85) } else { muted.opacity(0.7) }),
                )
                .child(line(w, if selected { text } else { text.opacity(0.55) }))
        }));
    div().flex().size_full().overflow_hidden().child(sidebar).child(list)
}

/// Selectable card: accent ring when `active`, faint ring on hover otherwise.
fn ring(id: impl Into<SharedString>, active: bool, t: &Tokens) -> Stateful<Div> {
    div()
        .id(id.into())
        .flex()
        .flex_col()
        .p(px(3.))
        .rounded(t.radius + px(5.))
        .border_2()
        .cursor_pointer()
        .border_color(if active { t.accent } else { gpui::transparent_black() })
        .when(!active, |d| d.hover(|h| h.border_color(t.border)))
}

/// Preview frame inside a `ring`.
fn frame(height: f32, t: &Tokens) -> Div {
    div().h(px(height)).w_full().rounded(t.radius + px(2.)).overflow_hidden().border_1().border_color(t.border)
}

fn check_badge(t: &Tokens) -> AnyElement {
    div()
        .size(px(16.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(t.accent)
        .child(icon("check", px(11.), t.accent_text))
        .into_any_element()
}

/// One block of settings: icon + title + subtitle, then its rows on a card.
fn section(icon_name: &'static str, title: &str, subtitle: &str, body: Vec<AnyElement>, t: &Tokens) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(t.spacing)
        .pt(t.spacing * 2.)
        .child(
            div()
                .flex()
                .items_center()
                .gap(t.spacing * 1.25)
                .child(
                    div()
                        .size(px(30.))
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .rounded(t.radius)
                        .bg(t.accent.opacity(0.14))
                        .child(icon(icon_name, px(16.), t.accent)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(div().text_size(t.font_size * 1.1).child(title.to_string()))
                        .child(div().text_size(t.font_size * 0.88).text_color(t.text_muted).child(subtitle.to_string())),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(t.spacing * 1.25)
                .p(t.spacing * 1.5)
                .rounded(t.radius + px(4.))
                .bg(t.bg_elevated)
                .border_1()
                .raised(t, Elevation::Low)
                .children(body),
        )
        .into_any_element()
}

/// Title (+ optional description) on the left, `control` on the right.
fn line(title: &str, desc: Option<&str>, control: AnyElement, t: &Tokens) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(t.spacing * 2.)
        .min_h(t.row_height * 1.2)
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(title.to_string())
                .when_some(desc, |d, s| d.child(div().text_size(t.font_size * 0.88).text_color(t.text_muted).child(s.to_string()))),
        )
        .child(div().flex_none().child(control))
        .into_any_element()
}

fn separator(t: &Tokens) -> AnyElement {
    div().h(px(1.)).w_full().bg(t.border).into_any_element()
}

/// Segmented control: one pill per option, the selected one filled with the accent.
fn segmented(id: &str, options: Vec<(&'static str, bool, Click)>, t: &Tokens) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(2.))
        .p(px(3.))
        .rounded(t.radius + px(3.))
        .bg(t.bg)
        .border_1()
        .border_color(t.border)
        .children(options.into_iter().map(|(label, selected, click)| {
            div()
                .id(SharedString::from(format!("{id}-{label}")))
                .px(t.spacing * 1.25)
                .h(t.row_height * 0.9)
                .flex()
                .items_center()
                .rounded(t.radius)
                .cursor_pointer()
                .text_size(t.font_size * 0.95)
                .when(selected, |d| d.bg(t.accent).text_color(t.accent_text))
                .when(!selected, |d| d.text_color(t.text_muted).hover(|h| h.bg(t.hover).text_color(t.text)))
                .child(label)
                .on_click(click)
        }))
        .into_any_element()
}

const DOT: f32 = 24.;

/// A round accent dot with a ring when selected.
fn dot(id: impl Into<SharedString>, color: Hsla, selected: bool, t: &Tokens) -> Stateful<Div> {
    div()
        .id(id.into())
        .size(px(DOT + 8.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_2()
        .cursor_pointer()
        .border_color(if selected { color } else { gpui::transparent_black() })
        .when(!selected, |d| d.hover(|h| h.border_color(t.border)))
}

fn dot_fill(color: Hsla) -> Div {
    div().size(px(DOT)).flex().items_center().justify_center().rounded_full().bg(color)
}

impl SettingsPage {
    pub(super) fn on_accent_input(&mut self, ev: &InputEvent, cx: &mut Context<Self>) {
        let InputEvent::Changed(text) = ev else { return };
        if text.trim().is_empty() {
            self.accent_error = false;
        } else {
            match parse_hex(text) {
                Some(c) => {
                    self.accent_error = false;
                    let c = Rgba(c.0 | 0xff);
                    self.edit(cx, |s| s.appearance.accent = Some(c));
                }
                None => self.accent_error = true,
            }
        }
        cx.notify();
    }

    /// Shows a custom accent's hex in the "Własny…" field; empty for presets / theme accent.
    pub(super) fn sync_accent_input(&mut self, accent: Option<Rgba>, cx: &mut Context<Self>) {
        let text = match settings::accent_choice(accent) {
            AccentChoice::Custom(c) => Rgba(c.0 | 0xff).to_string(),
            _ => String::new(),
        };
        self.accent_input.update(cx, |i, cx| i.set_text(text, None, cx));
        self.accent_error = false;
    }

    fn set_accent(&mut self, accent: Option<Rgba>, cx: &mut Context<Self>) {
        self.edit(cx, |s| s.appearance.accent = accent);
        self.sync_accent_input(accent, cx);
    }

    fn choose_mode(&mut self, c: ModeChoice, cx: &mut Context<Self>) {
        self.edit(cx, |s| settings::set_mode_choice(&mut s.theme, &mut s.appearance, c));
        if let Some(t) = self.active_theme(cx) {
            self.sync_inputs(&t, cx);
        }
    }

    fn pick_gallery_theme(&mut self, name: String, cx: &mut Context<Self>) {
        // Also takes the theme's suggested backdrop (Szkło → rozmyte, OLED → pełne).
        let Some(themes) = self.ws.upgrade().map(|w| w.read(cx).themes.clone()) else { return };
        self.edit(cx, move |s| settings::pick_gallery_theme(&themes, &mut s.theme, &mut s.appearance, &name));
        if let Some(t) = self.active_theme(cx) {
            self.sync_inputs(&t, cx);
        }
    }

    fn edit_look(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Appearance) + 'static) {
        self.edit(cx, |s| f(&mut s.appearance));
    }

    /// Sections Tryb, Motyw, Kolor akcentu, Tło okna, Styl.
    pub(super) fn render_look(&mut self, s: &Settings, themes: &[Theme], system_dark: bool, t: &Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let a = &s.appearance;
        let manual_dark = settings::find_theme(themes, &s.theme).is_dark();
        let current_mode = settings::mode_choice(a, manual_dark);
        let base_name = settings::base_theme_name(&s.theme, a, system_dark).to_string();
        let base = settings::find_theme(themes, &base_name).clone();
        let mut out = Vec::new();

        // ---- Tryb ----
        let light = preview_colors(themes, &a.light_theme, a);
        let dark = preview_colors(themes, &a.dark_theme, a);
        let r = base.radius;
        let modes: [(ModeChoice, &str, &'static str, &str); 3] = [
            (ModeChoice::Light, "Jasny", "sun", "light"),
            (ModeChoice::Dark, "Ciemny", "moon", "dark"),
            (ModeChoice::System, "Jak w systemie", "sun-moon", "system"),
        ];
        let mode_cards = modes.into_iter().map(|(choice, label, ic, key)| {
            let active = current_mode == choice;
            let preview = match choice {
                ModeChoice::Light => frame(92., t).child(mini_window(&light, r)),
                ModeChoice::Dark => frame(92., t).child(mini_window(&dark, r)),
                ModeChoice::System => frame(92., t)
                    .flex()
                    .child(div().w(relative(0.5)).h_full().overflow_hidden().child(mini_window(&light, r)))
                    .child(div().w(relative(0.5)).h_full().overflow_hidden().child(mini_window(&dark, r))),
            };
            ring(format!("set-mode-{key}"), active, t)
                .child(preview)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.sp_half() * 1.5)
                        .px(px(4.))
                        .pt(px(8.))
                        .pb(px(4.))
                        .child(icon(ic, px(15.), if active { t.accent } else { t.text_muted }))
                        .child(div().flex_1().child(label.to_string()))
                        .when(active, |d| d.child(check_badge(t))),
                )
                .on_click(cx.listener(move |p, _, _, cx| p.choose_mode(choice, cx)))
        });
        let mode_note = match a.mode {
            Mode::System => format!(
                "Okno przełącza się samo: jasny „{}”, ciemny „{}”. Teraz: {}.",
                a.light_theme,
                a.dark_theme,
                if system_dark { "ciemny" } else { "jasny" }
            ),
            Mode::Manual => "Jasny i Ciemny używają motywów wybranych niżej w galerii.".to_string(),
        };
        out.push(section(
            "sun-moon",
            "Tryb",
            "Jasny, ciemny albo zgodnie z ustawieniem Windows",
            vec![
                div().grid().grid_cols(3).gap(t.spacing * 1.5).children(mode_cards).into_any_element(),
                div().text_size(t.font_size * 0.88).text_color(t.text_muted).child(mode_note).into_any_element(),
            ],
            t,
        ));

        // ---- Motyw ----
        let mut gallery: Vec<AnyElement> = Vec::new();
        for (group, want_dark) in [("Ciemne", true), ("Jasne", false)] {
            let members: Vec<&Theme> = themes.iter().filter(|th| th.is_dark() == want_dark).collect();
            if members.is_empty() {
                continue;
            }
            let slot = if a.mode == Mode::System { if want_dark { " · dla trybu ciemnego" } else { " · dla trybu jasnego" } } else { "" };
            gallery.push(
                div()
                    .flex()
                    .items_center()
                    .gap(t.sp_half())
                    .when(want_dark, |d| d.pt(px(2.)))
                    .when(!want_dark, |d| d.pt(t.spacing))
                    .text_size(t.font_size * 0.9)
                    .text_color(t.text_muted)
                    .child(icon(if want_dark { "moon" } else { "sun" }, px(13.), t.text_muted))
                    .child(format!("{group} ({}){slot}", members.len()))
                    .into_any_element(),
            );
            let cards = members.into_iter().map(|th| {
                let picked = settings::theme_is_picked(&s.theme, a, &th.name, want_dark);
                let colors = preview_colors(themes, &th.name, a);
                let name = th.name.clone();
                let user = !super::appearance::is_bundled(&th.name, &self.bundled);
                ring(SharedString::from(format!("set-gal-{}", th.name)), picked, t)
                    .child(frame(64., t).child(mini_window(&colors, th.radius)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.sp_half())
                            .px(px(3.))
                            .pt(px(6.))
                            .pb(px(2.))
                            .min_w_0()
                            .child(div().size(px(8.)).flex_none().rounded_full().bg(hsla(th.colors.accent)))
                            .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().text_size(t.font_size * 0.92).child(th.name.clone()))
                            .when(user, |d| d.child(icon("pencil", px(11.), t.text_muted)))
                            .when(picked, |d| d.child(check_badge(t))),
                    )
                    .on_click(cx.listener(move |p, _, _, cx| p.pick_gallery_theme(name.clone(), cx)))
            });
            gallery.push(div().grid().grid_cols(4).gap(t.spacing).children(cards).into_any_element());
        }
        out.push(section("palette", "Motyw", "Kolory okna — kliknij, aby wybrać", gallery, t));

        // ---- Kolor akcentu ----
        let choice = settings::accent_choice(a.accent);
        let theme_accent = hsla(base.colors.accent);
        let mut dots: Vec<AnyElement> = Vec::new();
        let label_of = |c: AccentChoice| -> String {
            match c {
                AccentChoice::FromTheme => "Z motywu".into(),
                AccentChoice::Preset(i) => ACCENTS[i].0.into(),
                AccentChoice::Custom(c) => format!("Własny {}", Rgba(c.0 | 0xff)),
            }
        };
        // Each dot cell is DOT+8 wide; the selected one carries its name underneath.
        let cell = |content: Stateful<Div>, selected: bool, label: String| -> AnyElement {
            div()
                .relative()
                .flex_none()
                .child(content)
                .when(selected, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(DOT + 12.))
                            .left(px(-44.))
                            .w(px(DOT + 8. + 88.))
                            .flex()
                            .justify_center()
                            .text_size(t.font_size * 0.85)
                            .text_color(t.text)
                            .child(label),
                    )
                })
                .into_any_element()
        };
        let sel = matches!(choice, AccentChoice::FromTheme);
        dots.push(cell(
            dot("set-acc-theme", theme_accent, sel, t)
                .tooltip(|_, cx| crate::jobs_panel::tooltip("Z motywu", cx))
                .child(dot_fill(theme_accent).child(icon(if sel { "check" } else { "palette" }, px(13.), hsla(settings::appearance::readable_on(base.colors.accent)))))
                .on_click(cx.listener(|p, _, _, cx| p.set_accent(None, cx))),
            sel,
            label_of(AccentChoice::FromTheme),
        ));
        dots.push(div().w(px(1.)).h(px(DOT)).mx(t.sp_half()).bg(t.border).into_any_element());
        for (i, &(name, c)) in ACCENTS.iter().enumerate() {
            let sel = choice == AccentChoice::Preset(i);
            let color = hsla(Rgba(c));
            dots.push(cell(
                dot(format!("set-acc-{i}"), color, sel, t)
                    .tooltip(move |_, cx| crate::jobs_panel::tooltip(name, cx))
                    .child(dot_fill(color).when(sel, |d| d.child(icon("check", px(13.), hsla(settings::appearance::readable_on(Rgba(c)))))))
                    .on_click(cx.listener(move |p, _, _, cx| p.set_accent(Some(Rgba(c)), cx))),
                sel,
                name.to_string(),
            ));
        }
        let custom = match choice {
            AccentChoice::Custom(c) => Some(c),
            _ => None,
        };
        dots.push(div().w(px(1.)).h(px(DOT)).mx(t.sp_half()).bg(t.border).into_any_element());
        dots.push(cell(
            dot("set-acc-custom", custom.map(hsla).unwrap_or(t.text_muted), custom.is_some(), t)
                .tooltip(|_, cx| crate::jobs_panel::tooltip("Własny kolor", cx))
                .child(match custom {
                    Some(c) => dot_fill(hsla(Rgba(c.0 | 0xff))).child(icon("check", px(13.), hsla(settings::appearance::readable_on(Rgba(c.0 | 0xff))))),
                    None => dot_fill(gpui::transparent_black()).border_1().border_dashed().border_color(t.text_muted).child(icon("pipette", px(13.), t.text_muted)),
                })
                .on_click(cx.listener(|p, _, w, cx| {
                    let h = gpui::Focusable::focus_handle(p.accent_input.read(cx), cx);
                    h.focus(w, cx);
                })),
            custom.is_some(),
            label_of(choice),
        ));
        let accent_err = self.accent_error;
        out.push(section(
            "droplet",
            "Kolor akcentu",
            "Przyciski, zaznaczenie i wyróżnienia",
            vec![
                div().flex().items_center().gap(px(2.)).mb(px(22.)).children(dots).into_any_element(),
                separator(t),
                line(
                    "Własny…",
                    Some(if accent_err { "Nieprawidłowy kolor — wpisz #rrggbb" } else { "Wpisz kolor w formacie #rrggbb" }),
                    div()
                        .flex()
                        .items_center()
                        .gap(t.sp_half())
                        .child(div().size(px(18.)).rounded_full().border_1().border_color(t.border).bg(hsla(base.colors.accent)).when_some(a.accent, |d, c| d.bg(hsla(Rgba(c.0 | 0xff)))))
                        .child(input_box(&self.accent_input, 130., accent_err, t))
                        .into_any_element(),
                    t,
                ),
                separator(t),
                checkbox("set-acc-sel", "Zaznaczenie w kolorze akcentu", a.selection_from_accent, t)
                    .on_click(cx.listener(|p, _, _, cx| p.edit_look(cx, |a| a.selection_from_accent = !a.selection_from_accent)))
                    .into_any_element(),
            ],
            t,
        ));

        // ---- Tło okna ----
        let backdrops: [(Backdrop, &'static str); 4] =
            [(Backdrop::Solid, "Pełne"), (Backdrop::Mica, "Mica"), (Backdrop::MicaAlt, "Mica Alt"), (Backdrop::Blur, "Rozmyte")];
        let opts = backdrops
            .into_iter()
            .map(|(b, label)| (label, a.backdrop == b, Box::new(cx.listener(move |p, _, _, cx| p.edit_look(cx, move |a| a.backdrop = b))) as Click))
            .collect();
        let mut bg_rows = vec![line("Materiał tła", Some("Mica wymaga Windows 11"), segmented("set-bd", opts, t), t)];
        if a.backdrop != Backdrop::Solid {
            let minus: Click = Box::new(cx.listener(|p, _, _, cx| p.edit_look(cx, |a| a.surface_opacity = settings::step_opacity(a.surface_opacity, -5))));
            let plus: Click = Box::new(cx.listener(|p, _, _, cx| p.edit_look(cx, |a| a.surface_opacity = settings::step_opacity(a.surface_opacity, 5))));
            bg_rows.push(separator(t));
            bg_rows.push(line(
                "Krycie powierzchni",
                Some("Mniej = więcej tła pulpitu prześwituje (40–100%)"),
                stepper("set-opacity", format!("{}%", settings::opacity_percent(a.surface_opacity)), t, minus, plus),
                t,
            ));
        }
        out.push(section("app-window", "Tło okna", "Przezroczystość i materiał okna", bg_rows, t));

        // ---- Styl ----
        let content = [(ContentStyle::Card, "Lista na karcie"), (ContentStyle::Flat, "Płasko")]
            .into_iter()
            .map(|(v, label)| (label, a.content_style == v, Box::new(cx.listener(move |p, _, _, cx| p.edit_look(cx, move |a| a.content_style = v))) as Click))
            .collect();
        let favs = [(FavoritesStyle::Tiles, "Kafelki"), (FavoritesStyle::List, "Lista")]
            .into_iter()
            .map(|(v, label)| (label, a.favorites_style == v, Box::new(cx.listener(move |p, _, _, cx| p.edit_look(cx, move |a| a.favorites_style = v))) as Click))
            .collect();
        let bars = [(TitleBar::Custom, "Własny"), (TitleBar::System, "Systemowy")]
            .into_iter()
            .map(|(v, label)| (label, a.title_bar == v, Box::new(cx.listener(move |p, _, _, cx| p.edit_look(cx, move |a| a.title_bar = v))) as Click))
            .collect();
        out.push(section(
            "layers",
            "Styl",
            "Układ powierzchni okna",
            vec![
                line("Lista plików", Some("Na zaokrąglonej karcie obok panelu albo płasko"), segmented("set-content", content, t), t),
                separator(t),
                line("Ulubione", Some("Kolorowe kafelki albo zwykła lista"), segmented("set-favs", favs, t), t),
                separator(t),
                line("Pasek tytułu", Some("Zmiana działa po ponownym uruchomieniu"), segmented("set-titlebar", bars, t), t),
                separator(t),
                line(
                    "Płynne animacje",
                    Some("Menu, okna, panele i zmiana folderu; wyłączone = wszystko od razu"),
                    checkbox("set-anim", if s.layout.animations { "Włączone" } else { "Wyłączone" }, s.layout.animations, t)
                        .on_click(cx.listener(|p, _, _, cx| p.edit(cx, |s| s.layout.animations = !s.layout.animations)))
                        .into_any_element(),
                    t,
                ),
            ],
            t,
        ));
        out
    }
}
