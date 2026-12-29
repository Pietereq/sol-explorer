//! Settings page (Wygląd, Układ, Skróty, Rozmiary folderów, Integracja z Windows). Opened with `ctrl-,` or the
//! toolbar button; it covers the toolbar and file list until closed with "×" or Esc.
//!
//! Every change goes straight into `Workspace::settings`/`themes`, is applied live with
//! `Workspace::apply_settings`, and is written to disk 500 ms after the last change.
mod appearance;
mod general;
mod integration;
mod layout;
mod look;
mod shortcuts;
mod sizes;

use crate::a11y::{Accessible, toggled};
use crate::text_input::{InputEvent, TextInput};
use crate::theme::{Tokens, tokens};
use crate::workspace::Workspace;
use ek_core::settings::{self, Action, Settings, Theme};
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, FocusHandle, KeyDownEvent, SharedString,
    Subscription, Task, WeakEntity, Window, div, prelude::*, px,
};
use std::time::Duration;

const SAVE_DELAY: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    General,
    Appearance,
    Layout,
    Shortcuts,
    Sizes,
    Integration,
}

impl Section {
    const ALL: [Section; 6] = [Section::General, Section::Appearance, Section::Layout, Section::Shortcuts, Section::Sizes, Section::Integration];

    fn label(self) -> &'static str {
        match self {
            Section::General => ek_core::tr("Ogólne", "General"),
            Section::Appearance => ek_core::tr("Wygląd", "Appearance"),
            Section::Layout => ek_core::tr("Układ", "Layout"),
            Section::Shortcuts => ek_core::tr("Skróty", "Shortcuts"),
            Section::Sizes => ek_core::tr("Rozmiary folderów", "Folder sizes"),
            Section::Integration => ek_core::tr("Integracja z Windows", "Windows integration"),
        }
    }
}

/// A shortcut being recorded: the action and the keystroke pressed so far.
struct Capture {
    action: Action,
    keys: Option<String>,
}

pub struct SettingsPage {
    ws: WeakEntity<Workspace>,
    section: Section,
    focus: FocusHandle,
    capture_focus: FocusHandle,
    /// Names of the bundled themes (edits to these go to a user copy).
    bundled: Vec<String>,
    color_inputs: Vec<Entity<TextInput>>,
    color_errors: Vec<bool>,
    font_input: Entity<TextInput>,
    tint_input: Entity<TextInput>,
    tint_error: bool,
    new_theme_input: Entity<TextInput>,
    /// "Własny…" accent hex field.
    accent_input: Entity<TextInput>,
    accent_error: bool,
    /// "Zaawansowane" (per-color editor, metrics, font…) expanded.
    advanced_open: bool,
    /// Result of "Zapisz jako nowy motyw": (text, is_error).
    theme_msg: Option<(String, bool)>,
    capture: Option<Capture>,
    path_input: Entity<TextInput>,
    path_msg: Option<String>,
    save_task: Option<Task<()>>,
    /// "Integracja z Windows" section state.
    integration: integration::State,
    _subs: Vec<Subscription>,
}

impl SettingsPage {
    fn new(ws: WeakEntity<Workspace>, theme: &Theme, accent: Option<settings::Rgba>, cx: &mut Context<Self>) -> Self {
        let color_inputs: Vec<Entity<TextInput>> =
            appearance::COLOR_FIELDS.iter().map(|_| cx.new(|cx| TextInput::new("#rrggbb", cx))).collect();
        let font_input = cx.new(|cx| TextInput::new("Segoe UI", cx));
        let tint_input = cx.new(|cx| TextInput::new(ek_core::tr("brak (np. #00000040)", "none (e.g. #00000040)"), cx));
        let new_theme_input = cx.new(|cx| TextInput::new(ek_core::tr("Nazwa nowego motywu", "Name of the new theme"), cx));
        let path_input = cx.new(|cx| TextInput::new(ek_core::tr("Ścieżka folderu, np. D:\\Gry", "Folder path, e.g. D:\\Games"), cx));
        let accent_input = cx.new(|cx| TextInput::new("#rrggbb", cx));
        let mut subs = Vec::new();
        for (i, input) in color_inputs.iter().enumerate() {
            subs.push(cx.subscribe(input, move |p: &mut Self, _, ev: &InputEvent, cx| p.on_color_input(i, ev, cx)));
        }
        subs.push(cx.subscribe(&font_input, |p: &mut Self, _, ev: &InputEvent, cx| p.on_font_input(ev, cx)));
        subs.push(cx.subscribe(&tint_input, |p: &mut Self, _, ev: &InputEvent, cx| p.on_tint_input(ev, cx)));
        subs.push(cx.subscribe(&new_theme_input, |p: &mut Self, _, ev: &InputEvent, cx| {
            if let InputEvent::Submit(name) = ev {
                p.save_as_new_theme(name.to_string(), cx);
            }
        }));
        subs.push(cx.subscribe(&accent_input, |p: &mut Self, _, ev: &InputEvent, cx| p.on_accent_input(ev, cx)));
        subs.push(cx.subscribe(&path_input, |p: &mut Self, _, ev: &InputEvent, cx| {
            if let InputEvent::Submit(text) = ev {
                p.add_typed_path(text.to_string(), cx);
            }
        }));
        let mut page = SettingsPage {
            ws,
            section: Section::Appearance,
            focus: cx.focus_handle(),
            capture_focus: cx.focus_handle(),
            bundled: settings::bundled_themes().into_iter().map(|t| t.name).collect(),
            color_errors: vec![false; color_inputs.len()],
            color_inputs,
            font_input,
            tint_input,
            tint_error: false,
            new_theme_input,
            accent_input,
            accent_error: false,
            advanced_open: false,
            theme_msg: None,
            capture: None,
            path_input,
            path_msg: None,
            save_task: None,
            integration: Default::default(),
            _subs: subs,
        };
        page.sync_inputs(theme, cx);
        page.sync_accent_input(accent, cx);
        page
    }

    /// True while a shortcut is being recorded (keys must reach the page, not the app).
    pub fn capturing(&self) -> bool {
        self.capture.is_some()
    }

    /// Fills the theme inputs from `theme` and clears their errors.
    fn sync_inputs(&mut self, theme: &Theme, cx: &mut Context<Self>) {
        for (i, (key, _)) in appearance::COLOR_FIELDS.iter().enumerate() {
            let text = appearance::color_get(&theme.colors, key).map(|c| c.to_string()).unwrap_or_default();
            self.color_inputs[i].update(cx, |inp, cx| inp.set_text(text, None, cx));
            self.color_errors[i] = false;
        }
        let font = theme.font_family.clone();
        self.font_input.update(cx, |inp, cx| inp.set_text(font, None, cx));
        let tint = theme.background_tint.map(|c| c.to_string()).unwrap_or_default();
        self.tint_input.update(cx, |inp, cx| inp.set_text(tint, None, cx));
        self.tint_error = false;
    }

    /// The theme the window is based on now (manual theme, or the system mode's light/dark one).
    fn active_theme(&self, cx: &App) -> Option<Theme> {
        let ws = self.ws.upgrade()?;
        let ws = ws.read(cx);
        let name = settings::base_theme_name(&ws.settings.theme, &ws.settings.appearance, ws.system_dark);
        Some(settings::find_theme(&ws.themes, name).clone())
    }

    /// Changes settings, applies them live and schedules the save.
    fn edit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Settings)) {
        let Some(ws) = self.ws.upgrade() else { return };
        ws.update(cx, |ws, cx| {
            f(&mut ws.settings);
            ws.settings_dirty = true;
            ws.apply_settings(cx);
        });
        self.schedule_save(cx);
        cx.notify();
    }

    /// Changes the active theme. A bundled theme is never edited in place: the first edit
    /// makes a user copy ("Noc (moja)") and switches to it.
    fn edit_theme(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Theme)) {
        let Some(ws) = self.ws.upgrade() else { return };
        let bundled = self.bundled.clone();
        ws.update(cx, |ws, cx| {
            let base = settings::base_theme_name(&ws.settings.theme, &ws.settings.appearance, ws.system_dark);
            let active = settings::find_theme(&ws.themes, base).clone();
            let name = if appearance::is_bundled(&active.name, &bundled) {
                let names: Vec<&str> = ws.themes.iter().map(|t| t.name.as_str()).collect();
                let mut copy = active.clone();
                copy.name = appearance::user_copy_name(&active.name, &names);
                let name = copy.name.clone();
                ws.themes.push(copy);
                name
            } else {
                active.name.clone()
            };
            if let Some(t) = ws.themes.iter_mut().find(|t| t.name == name) {
                f(t);
            }
            if !ws.dirty_themes.contains(&name) {
                ws.dirty_themes.push(name.clone());
            }
            let dark = ws.system_dark;
            let s = &mut ws.settings;
            settings::set_base_theme(&mut s.theme, &mut s.appearance, dark, &name);
            ws.settings_dirty = true;
            ws.apply_settings(cx);
        });
        self.schedule_save(cx);
        cx.notify();
    }

    /// Restarts the 500 ms save timer (dropping the old task cancels it).
    fn schedule_save(&mut self, cx: &mut Context<Self>) {
        self.save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            let _ = this.update(cx, |page, cx| {
                if let Some(ws) = page.ws.upgrade() {
                    ws.update(cx, |ws, _| ws.persist_settings());
                }
            });
        }));
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ws) = self.ws.upgrade() {
            ws.update(cx, |ws, cx| ws.close_settings(window, cx));
        }
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let m = &k.modifiers;
        if k.key == "escape" && !(m.control || m.alt || m.shift || m.platform) {
            cx.stop_propagation();
            self.close(window, cx);
        }
    }

    fn render_header(&self, t: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = Section::ALL.into_iter().map(|s| {
            let active = s == self.section;
            div()
                .id(SharedString::from(format!("set-sec-{}", s.label())))
                .control(gpui::Role::Tab, s.label(), t)
                .aria_selected(active)
                .px(t.spacing)
                .h(t.row_height)
                .flex()
                .items_center()
                .rounded(t.radius)
                .cursor_pointer()
                .when(active, |d| d.bg(t.selection))
                .when(!active, |d| d.text_color(t.text_muted).hover(|h| h.bg(t.hover).text_color(t.text)))
                .child(s.label())
                .on_click(cx.listener(move |p, _, _, cx| {
                    p.section = s;
                    p.capture = None;
                    cx.notify();
                }))
        });
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(t.sp_half())
            .px(t.spacing * 2.)
            .py(t.spacing)
            .border_b_1()
            .border_color(t.border)
            .child(div().text_size(t.font_size * 1.3).mr(t.spacing * 2.).child(ek_core::tr("Ustawienia", "Settings")))
            .children(tabs)
            .child(div().flex_1())
            .child(
                link("set-open-file", ek_core::tr("Otwórz plik ustawień", "Open the settings file"), t).on_click(cx.listener(|p, _, _, cx| {
                    if let Some(ws) = p.ws.upgrade() {
                        ws.update(cx, |ws, cx| ws.open_settings_file(cx));
                    }
                })),
            )
            .child(
                div()
                    .id("set-close")
                    .control(gpui::Role::Button, ek_core::tr("Zamknij ustawienia", "Close settings"), t)
                    .size(t.row_height)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(t.radius)
                    .cursor_pointer()
                    .text_size(t.font_size * 1.3)
                    .hover(|h| h.bg(t.hover))
                    .child("×")
                    .on_click(cx.listener(|p, _, w, cx| p.close(w, cx))),
            )
    }
}

impl Render for SettingsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let Some(ws) = self.ws.upgrade() else { return div().into_any_element() };
        let (settings, themes, current_dir, system_dark) = {
            let ws = ws.read(cx);
            (ws.settings.clone(), ws.themes.clone(), ws.current_dir(), ws.system_dark)
        };
        let body = match self.section {
            Section::General => self.render_general(&settings, &t, cx),
            Section::Appearance => self.render_appearance(&settings, &themes, system_dark, &t, cx),
            Section::Layout => self.render_layout(&settings, &t, cx),
            Section::Shortcuts => self.render_shortcuts(&settings, &t, cx),
            Section::Sizes => self.render_sizes(&settings, &current_dir, &t, cx),
            Section::Integration => self.render_integration(&t, cx),
        };
        div()
            .id("settings-page")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .flex()
            .flex_col()
            .size_full()
            .bg(t.bg)
            .child(self.render_header(&t, cx))
            .child(
                div()
                    .id("settings-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(t.spacing * 3.)
                    .py(t.spacing * 2.)
                    .child({
                        // Opening the page or switching sections: content slides up a little and fades in.
                        let content = div().max_w(px(760.)).flex().flex_col().gap(t.spacing).child(body);
                        crate::anim::enter(content, crate::anim::id("settings-section", self.section as u64), &t, crate::anim::PAGE, |d, v| {
                            d.mt(px(crate::anim::remaining(v, 12.))).opacity(crate::anim::fade(v, 0.))
                        })
                    }),
            )
            .into_any_element()
    }
}

// ---------- shared widgets ----------

fn heading(text: &str, t: &Tokens) -> AnyElement {
    div()
        .id(SharedString::from(format!("h-{text}")))
        .says(gpui::Role::Heading, text.to_string())
        .aria_level(2)
        .pt(t.spacing * 1.5)
        .pb(t.sp_half())
        .text_size(t.font_size * 1.1)
        .border_b_1()
        .border_color(t.border)
        .child(text.to_string())
        .into_any_element()
}

fn note(text: impl Into<SharedString>, t: &Tokens) -> AnyElement {
    let text = text.into();
    div()
        .id(SharedString::from(format!("n-{text}")))
        .says(gpui::Role::Label, text.clone())
        .text_size(t.font_size * 0.9)
        .text_color(t.text_muted)
        .child(text)
        .into_any_element()
}

/// A labelled row: label on the left (fixed width), controls on the right.
fn row(label: impl Into<SharedString>, t: &Tokens) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(t.spacing)
        .min_h(t.row_height * 1.2)
        .child(div().w(px(220.)).flex_none().child(label.into()))
}

fn button(id: impl Into<SharedString>, label: impl Into<SharedString>, t: &Tokens) -> gpui::Stateful<gpui::Div> {
    let label = label.into();
    div()
        .id(id.into())
        .control(gpui::Role::Button, label.clone(), t)
        .flex_none()
        .px(t.spacing)
        .h(t.row_height)
        .flex()
        .items_center()
        .justify_center()
        .rounded(t.radius)
        .border_1()
        .border_color(t.highlight)
        .bg(t.bg_elevated)
        .cursor_pointer()
        .hover(|h| h.bg(t.hover))
        .child(label)
}

/// A button shown as selected (one of a group, e.g. density).
fn choice(id: impl Into<SharedString>, label: impl Into<SharedString>, selected: bool, t: &Tokens) -> gpui::Stateful<gpui::Div> {
    let b = button(id, label, t).role(gpui::Role::RadioButton).aria_toggled(toggled(selected));
    if selected { b.bg(t.accent).text_color(t.accent_text).border_color(t.accent) } else { b }
}

fn disabled(b: gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div> {
    b.opacity(0.35).cursor_default()
}

fn link(id: &'static str, label: &'static str, t: &Tokens) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .control(gpui::Role::Button, label, t)
        .px(t.sp_half())
        .text_color(t.accent)
        .cursor_pointer()
        .hover(|h| h.underline())
        .child(label)
}

/// Checkbox-like toggle with a label.
fn checkbox(id: impl Into<SharedString>, label: impl Into<SharedString>, on: bool, t: &Tokens) -> gpui::Stateful<gpui::Div> {
    let label = label.into();
    div()
        .id(id.into())
        .control(gpui::Role::CheckBox, label.clone(), t)
        .aria_toggled(toggled(on))
        .flex()
        .items_center()
        .gap(t.spacing)
        .min_h(t.row_height)
        .cursor_pointer()
        .child(
            div()
                .size(t.font_size * 1.2)
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .rounded(t.radius / 2.)
                .border_1()
                .border_color(if on { t.accent } else { t.border })
                .when(on, |d| d.bg(t.accent).text_color(t.accent_text))
                .text_size(t.font_size * 0.85)
                .child(if on { "✓" } else { "" }),
        )
        .child(label)
}

/// A text input in a bordered box; red border when `error`.
fn input_box(input: &Entity<TextInput>, width: f32, error: bool, t: &Tokens) -> AnyElement {
    div()
        .w(px(width))
        .flex_none()
        .h(t.row_height)
        .px(t.sp_half() * 1.5)
        .flex()
        .items_center()
        .rounded(t.radius)
        .bg(t.bg_elevated)
        .border_1()
        .border_color(if error { t.danger } else { t.border })
        .overflow_hidden()
        .child(input.clone())
        .into_any_element()
}

type Click = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// `−  value  +` control.
fn stepper(id: &str, value: String, t: &Tokens, minus: Click, plus: Click) -> AnyElement {
    let more = ek_core::trf!("Zwiększ, teraz {value}", "Increase, now {value}");
    div()
        .flex()
        .items_center()
        .gap(t.sp_half())
        .child(button(format!("{id}-minus"), "−", t).aria_label(ek_core::trf!("Zmniejsz, teraz {value}", "Decrease, now {value}")).w(t.row_height).on_click(minus))
        .child(div().w(px(70.)).flex().justify_center().child(value))
        .child(button(format!("{id}-plus"), "+", t).aria_label(more).w(t.row_height).on_click(plus))
        .into_any_element()
}

// ---------- Workspace integration ----------

impl Workspace {
    pub fn settings_open(&self) -> bool {
        self.settings_page.is_some()
    }

    /// OpenSettings action / toolbar button: opens the page, or closes it when open.
    pub fn toggle_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open() {
            self.close_settings(window, cx);
        } else {
            self.open_settings(window, cx);
        }
    }

    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_page.is_none() {
            let weak = cx.weak_entity();
            let base = settings::base_theme_name(&self.settings.theme, &self.settings.appearance, self.system_dark);
            let theme = settings::find_theme(&self.themes, base).clone();
            let accent = self.settings.appearance.accent;
            self.menu = None;
            self.renaming = None;
            self.path_editing = false;
            self.settings_page = Some(cx.new(|cx| SettingsPage::new(weak, &theme, accent, cx)));
        }
        if let Some(p) = &self.settings_page {
            p.read(cx).focus.clone().focus(window, cx);
        }
        cx.notify();
    }

    /// Closes the page, writing any change still waiting for the debounce timer.
    pub fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_dirty || !self.dirty_themes.is_empty() {
            self.persist_settings();
        }
        self.settings_page = None;
        self.list_focus.focus(window, cx);
        cx.notify();
    }

    /// Whether the settings page is recording a shortcut.
    pub fn settings_capturing(&self, cx: &App) -> bool {
        self.settings_page.as_ref().is_some_and(|p| p.read(cx).capturing())
    }

    /// Writes edited user themes, then settings.toml.
    pub fn persist_settings(&mut self) {
        for name in std::mem::take(&mut self.dirty_themes) {
            if let Some(t) = self.themes.iter().find(|t| t.name == name) {
                if let Err(e) = settings::save_theme(&self.settings_dir, t) {
                    self.warnings.push(ek_core::trf!("Nie udało się zapisać motywu \"{name}\": {e}", "Could not save the theme \"{name}\": {e}"));
                }
            }
        }
        self.save_settings();
        self.settings_dirty = false;
    }
}
