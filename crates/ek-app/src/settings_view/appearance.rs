//! Wygląd: theme picker, colors, metrics, density, font, tint, save-as-theme.
use super::{SettingsPage, button, choice, heading, input_box, note, row, stepper};
use crate::text_input::InputEvent;
use crate::theme::Tokens;
use ek_core::settings::{self, Colors, Density, Rgba, Settings, Theme};
use gpui::{AnyElement, Context, SharedString, div, prelude::*, px, rgba};

/// Every `Colors` field: (key, Polish label).
pub const COLOR_FIELDS: [(&str, &str); 11] = [
    ("accent", "Akcent"),
    ("accent_text", "Tekst na akcencie"),
    ("bg", "Tło listy"),
    ("bg_elevated", "Tło okien i menu"),
    ("sidebar", "Panel boczny"),
    ("text", "Tekst"),
    ("text_muted", "Tekst przygaszony"),
    ("border", "Obramowanie"),
    ("selection", "Zaznaczenie"),
    ("hover", "Podświetlenie"),
    ("danger", "Ostrzeżenie"),
];

/// Mutable access to a color by its `COLOR_FIELDS` key.
pub fn color_mut<'a>(c: &'a mut Colors, key: &str) -> Option<&'a mut Rgba> {
    Some(match key {
        "bg" => &mut c.bg,
        "bg_elevated" => &mut c.bg_elevated,
        "sidebar" => &mut c.sidebar,
        "text" => &mut c.text,
        "text_muted" => &mut c.text_muted,
        "accent" => &mut c.accent,
        "accent_text" => &mut c.accent_text,
        "border" => &mut c.border,
        "selection" => &mut c.selection,
        "hover" => &mut c.hover,
        "danger" => &mut c.danger,
        _ => return None,
    })
}

pub fn color_get(c: &Colors, key: &str) -> Option<Rgba> {
    let mut c = c.clone();
    color_mut(&mut c, key).map(|x| *x)
}

/// `#rrggbb`, `#rrggbbaa`, also without `#`; surrounding spaces ignored.
pub fn parse_hex(s: &str) -> Option<Rgba> {
    let s = s.trim();
    let hex = s.strip_prefix('#').unwrap_or(s);
    Rgba::parse(&format!("#{hex}")).ok()
}

/// Tint field: empty → `Ok(None)` (no tint), valid hex → `Ok(Some)`, else `Err`.
pub fn parse_tint(s: &str) -> Result<Option<Rgba>, ()> {
    if s.trim().is_empty() {
        return Ok(None);
    }
    parse_hex(s).map(Some).ok_or(())
}

/// `v + delta` clamped to `lo..=hi`; a non-finite `v` resets to `lo`.
pub fn step(v: f32, delta: f32, lo: f32, hi: f32) -> f32 {
    if !v.is_finite() {
        return lo;
    }
    (v + delta).clamp(lo, hi)
}

pub fn is_bundled(name: &str, bundled: &[String]) -> bool {
    bundled.iter().any(|b| same(b, name))
}

fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// Name for the user's editable copy of a bundled theme: "Noc (moja)", then
/// "Noc (moja 2)", … — never one of `existing` (case-insensitive).
pub fn user_copy_name(base: &str, existing: &[&str]) -> String {
    let base = base.trim();
    (1..)
        .map(|n| if n == 1 { format!("{base} (moja)") } else { format!("{base} (moja {n})") })
        .find(|c| !existing.iter().any(|e| same(e, c)))
        .expect("infinite candidates")
}

/// Validates a "Zapisz jako nowy motyw" name; returns the trimmed name or a Polish error.
pub fn new_theme_name(raw: &str, themes: &[Theme]) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err("Podaj nazwę motywu.".into());
    }
    if themes.iter().any(|t| same(&t.name, name)) {
        return Err(format!("Motyw \"{name}\" już istnieje."));
    }
    Ok(name.to_string())
}

/// (label, min, max, step) of each theme metric stepper, with its getter/setter.
type Metric = (&'static str, f32, f32, f32, fn(&Theme) -> f32, fn(&mut Theme, f32));

const METRICS: [Metric; 4] = [
    ("Zaokrąglenie rogów", 0.0, 32.0, 1.0, |t| t.radius, |t, v| t.radius = v),
    ("Odstępy", 0.0, 32.0, 1.0, |t| t.spacing, |t, v| t.spacing = v),
    ("Rozmiar czcionki", 8.0, 40.0, 1.0, |t| t.font_size, |t, v| t.font_size = v),
    ("Wysokość wiersza", 16.0, 80.0, 2.0, |t| t.row_height, |t, v| t.row_height = v),
];

const DENSITIES: [(Density, &str); 3] = [
    (Density::Compact, "Kompaktowa"),
    (Density::Normal, "Normalna"),
    (Density::Comfortable, "Wygodna"),
];

impl SettingsPage {
    pub(super) fn on_color_input(&mut self, i: usize, ev: &InputEvent, cx: &mut Context<Self>) {
        let InputEvent::Changed(text) = ev else { return };
        let key = COLOR_FIELDS[i].0;
        match parse_hex(text) {
            Some(c) => {
                self.color_errors[i] = false;
                let current = self.active_theme(cx).and_then(|t| color_get(&t.colors, key));
                if current != Some(c) {
                    self.edit_theme(cx, |t| {
                        if let Some(slot) = color_mut(&mut t.colors, key) {
                            *slot = c;
                        }
                    });
                }
            }
            None => self.color_errors[i] = true,
        }
        cx.notify();
    }

    pub(super) fn on_font_input(&mut self, ev: &InputEvent, cx: &mut Context<Self>) {
        let InputEvent::Changed(text) = ev else { return };
        let font = text.trim().to_string();
        if font.is_empty() || self.active_theme(cx).is_some_and(|t| t.font_family == font) {
            return;
        }
        self.edit_theme(cx, |t| t.font_family = font);
    }

    pub(super) fn on_tint_input(&mut self, ev: &InputEvent, cx: &mut Context<Self>) {
        let InputEvent::Changed(text) = ev else { return };
        match parse_tint(text) {
            Ok(tint) => {
                self.tint_error = false;
                if self.active_theme(cx).is_some_and(|t| t.background_tint != tint) {
                    self.edit_theme(cx, |t| t.background_tint = tint);
                }
            }
            Err(()) => self.tint_error = true,
        }
        cx.notify();
    }

    fn select_theme(&mut self, name: String, cx: &mut Context<Self>) {
        self.edit(cx, |s| s.theme = name);
        if let Some(t) = self.active_theme(cx) {
            self.sync_inputs(&t, cx);
        }
    }

    pub(super) fn save_as_new_theme(&mut self, raw: String, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.upgrade() else { return };
        let result = ws.update(cx, |ws, cx| {
            let name = new_theme_name(&raw, &ws.themes)?;
            let mut theme = settings::find_theme(&ws.themes, &ws.settings.theme).clone();
            theme.name = name.clone();
            settings::save_theme(&ws.settings_dir, &theme).map_err(|e| format!("Nie udało się zapisać motywu: {e}"))?;
            ws.themes.push(theme);
            ws.settings.theme = name.clone();
            ws.settings_dirty = true;
            ws.apply_settings(cx);
            Ok::<String, String>(name)
        });
        match result {
            Ok(name) => {
                self.theme_msg = Some((format!("Zapisano motyw „{name}” i ustawiono go jako aktywny."), false));
                self.new_theme_input.update(cx, |i, cx| i.set_text("", None, cx));
                self.schedule_save(cx);
            }
            Err(e) => self.theme_msg = Some((e, true)),
        }
        cx.notify();
    }

    fn reset_appearance(&mut self, cx: &mut Context<Self>) {
        self.edit(cx, |s| {
            s.theme = settings::theme::DEFAULT_THEME.to_string();
            s.layout.density = Density::default();
        });
        if let Some(t) = self.active_theme(cx) {
            self.sync_inputs(&t, cx);
        }
        self.theme_msg = None;
    }

    pub(super) fn render_appearance(&mut self, s: &Settings, themes: &[Theme], t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let active = settings::find_theme(themes, &s.theme).clone();
        let mut out: Vec<AnyElement> = Vec::new();

        out.push(heading("Motyw", t));
        out.push(
            div()
                .flex()
                .flex_wrap()
                .gap(t.sp_half())
                .children(themes.iter().enumerate().map(|(i, th)| {
                    let name = th.name.clone();
                    choice(format!("set-theme-{i}"), th.name.clone(), th.name == active.name, t)
                        .child(div().ml(t.sp_half()).size(t.font_size * 0.8).rounded(t.radius / 2.).bg(rgba(th.colors.accent.0)))
                        .on_click(cx.listener(move |p, _, _, cx| p.select_theme(name.clone(), cx)))
                }))
                .into_any_element(),
        );
        if is_bundled(&active.name, &self.bundled) {
            out.push(note("To motyw wbudowany — pierwsza zmiana utworzy jego kopię „(moja)”, oryginał zostaje bez zmian.", t));
        }

        out.push(heading("Kolory", t));
        for (i, (key, label)) in COLOR_FIELDS.iter().enumerate() {
            let color = color_get(&active.colors, key).unwrap_or(Rgba(0));
            let err = self.color_errors[i];
            out.push(
                row(*label, t)
                    .child(
                        div()
                            .size(t.row_height * 0.8)
                            .flex_none()
                            .rounded(t.radius / 2.)
                            .border_1()
                            .border_color(t.border)
                            .bg(rgba(color.0)),
                    )
                    .child(input_box(&self.color_inputs[i], 130., err, t))
                    .when(err, |d| d.child(div().text_color(t.danger).text_size(t.font_size * 0.9).child("Nieprawidłowy kolor (#rrggbb lub #rrggbbaa)")))
                    .into_any_element(),
            );
        }

        out.push(heading("Rozmiary i czcionka", t));
        for (mi, &(label, lo, hi, d, get, set)) in METRICS.iter().enumerate() {
            let v = get(&active);
            let minus = Box::new(cx.listener(move |p, _, _, cx| p.edit_theme(cx, |t| set(t, step(get(t), -d, lo, hi)))));
            let plus = Box::new(cx.listener(move |p, _, _, cx| p.edit_theme(cx, |t| set(t, step(get(t), d, lo, hi)))));
            out.push(row(label, t).child(stepper(&format!("set-metric-{mi}"), format!("{v:.0} px"), t, minus, plus)).into_any_element());
        }
        out.push(
            row("Gęstość listy", t)
                .children(DENSITIES.iter().map(|&(d, label)| {
                    choice(SharedString::from(format!("set-density-{label}")), label, s.layout.density == d, t)
                        .on_click(cx.listener(move |p, _, _, cx| p.edit(cx, |s| s.layout.density = d)))
                }))
                .into_any_element(),
        );
        out.push(row("Czcionka", t).child(input_box(&self.font_input, 220., false, t)).into_any_element());
        out.push(
            row("Odcień tła", t)
                .child(input_box(&self.tint_input, 180., self.tint_error, t))
                .child(note(if self.tint_error { "Nieprawidłowy kolor" } else { "przezroczystość = siła (np. #5aa2f720)" }, t))
                .into_any_element(),
        );

        out.push(heading("Własny motyw", t));
        out.push(
            row("Zapisz jako nowy motyw", t)
                .child(input_box(&self.new_theme_input, 220., self.theme_msg.as_ref().is_some_and(|m| m.1), t))
                .child(button("set-save-theme", "Zapisz", t).on_click(cx.listener(|p, _, _, cx| {
                    let name = p.new_theme_input.read(cx).text().to_string();
                    p.save_as_new_theme(name, cx);
                })))
                .into_any_element(),
        );
        if let Some((msg, err)) = &self.theme_msg {
            out.push(div().text_color(if *err { t.danger } else { t.text_muted }).child(msg.clone()).into_any_element());
        }
        out.push(
            div()
                .pt(t.spacing)
                .child(button("set-reset-look", "Przywróć domyślne", t).on_click(cx.listener(|p, _, _, cx| p.reset_appearance(cx))))
                .child(div().pt(t.sp_half()).child(note("Ustawia motyw Noc i normalną gęstość. Twoje motywy zostają na liście.", t)))
                .into_any_element(),
        );
        div().flex().flex_col().gap(t.sp_half()).w(px(700.)).children(out).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_fields_cover_all_colors_and_are_distinct() {
        let mut c = Colors::default();
        for (i, (key, label)) in COLOR_FIELDS.iter().enumerate() {
            assert!(!label.is_empty());
            *color_mut(&mut c, key).unwrap() = Rgba(i as u32 + 1);
        }
        for (i, (key, _)) in COLOR_FIELDS.iter().enumerate() {
            assert_eq!(color_get(&c, key), Some(Rgba(i as u32 + 1)), "{key}");
        }
        // Every field changed → no field is left out of COLOR_FIELDS.
        let d = Colors::default();
        let all = |c: &Colors| [c.bg, c.bg_elevated, c.sidebar, c.text, c.text_muted, c.accent, c.accent_text, c.border, c.selection, c.hover, c.danger];
        for (a, b) in all(&c).iter().zip(all(&d).iter()) {
            assert_ne!(a, b);
        }
        assert!(color_mut(&mut c, "nope").is_none());
        assert!(color_get(&c, "nope").is_none());
    }

    #[test]
    fn hex_parsing() {
        assert_eq!(parse_hex("#ff0000"), Some(Rgba(0xff0000ff)));
        assert_eq!(parse_hex(" ff0000 "), Some(Rgba(0xff0000ff)));
        assert_eq!(parse_hex("#11223344"), Some(Rgba(0x11223344)));
        assert_eq!(parse_hex("#AbCdEf"), Some(Rgba(0xabcdefff)));
        assert_eq!(parse_hex("#fff"), None);
        assert_eq!(parse_hex("#gggggg"), None);
        assert_eq!(parse_hex(""), None);
        assert_eq!(parse_hex("##ff0000"), None);
    }

    #[test]
    fn tint_parsing() {
        assert_eq!(parse_tint("  "), Ok(None));
        assert_eq!(parse_tint("#00000080"), Ok(Some(Rgba(0x00000080))));
        assert_eq!(parse_tint("zz"), Err(()));
    }

    #[test]
    fn stepping_clamps() {
        assert_eq!(step(6.0, 1.0, 0.0, 32.0), 7.0);
        assert_eq!(step(0.0, -1.0, 0.0, 32.0), 0.0);
        assert_eq!(step(32.0, 1.0, 0.0, 32.0), 32.0);
        assert_eq!(step(f32::NAN, 1.0, 0.0, 32.0), 0.0);
    }

    #[test]
    fn bundled_detection_ignores_case() {
        let b = vec!["Noc".to_string(), "Dzień".to_string()];
        assert!(is_bundled("noc", &b));
        assert!(is_bundled(" Dzień ", &b));
        assert!(!is_bundled("Noc (moja)", &b));
    }

    #[test]
    fn user_copy_names_are_unique() {
        assert_eq!(user_copy_name("Noc", &["Noc", "Dzień"]), "Noc (moja)");
        assert_eq!(user_copy_name("Noc", &["Noc", "noc (MOJA)"]), "Noc (moja 2)");
        assert_eq!(user_copy_name("Noc", &["Noc", "Noc (moja)", "Noc (moja 2)"]), "Noc (moja 3)");
    }

    #[test]
    fn new_theme_name_validation() {
        let themes = vec![Theme::default(), Theme { name: "Mój".into(), ..Theme::default() }];
        assert_eq!(new_theme_name("  Fiolet ", &themes), Ok("Fiolet".to_string()));
        assert!(new_theme_name("   ", &themes).is_err());
        assert!(new_theme_name("noc", &themes).is_err());
        assert!(new_theme_name("MÓJ", &themes).is_err());
    }
}
