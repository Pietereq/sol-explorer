//! Skróty: every action with its keys; capture a new keystroke, warn about conflicts.
use super::{Capture, SettingsPage, button, choice, heading, note};
use crate::theme::Tokens;
use ek_core::settings::keys::normalize;
use ek_core::settings::{Action, Keymap, Settings};
use gpui::{AnyElement, Context, KeyDownEvent, SharedString, Window, div, prelude::*, px};

/// Polish label of an action.
pub fn action_label(a: Action) -> &'static str {
    match a {
        Action::Copy => ek_core::tr("Kopiuj", "Copy"),
        Action::Cut => ek_core::tr("Wytnij", "Cut"),
        Action::Paste => ek_core::tr("Wklej", "Paste"),
        Action::Delete => ek_core::tr("Usuń do Kosza", "Delete to Recycle Bin"),
        Action::DeletePermanent => ek_core::tr("Usuń trwale", "Delete permanently"),
        Action::Rename => ek_core::tr("Zmień nazwę", "Rename"),
        Action::NewFolder => ek_core::tr("Nowy folder", "New folder"),
        Action::NewTab => ek_core::tr("Nowa karta", "New tab"),
        Action::CloseTab => ek_core::tr("Zamknij kartę", "Close tab"),
        Action::NextTab => ek_core::tr("Następna karta", "Next tab"),
        Action::PrevTab => ek_core::tr("Poprzednia karta", "Previous tab"),
        Action::Back => ek_core::tr("Wstecz", "Back"),
        Action::Forward => ek_core::tr("Dalej", "Forward"),
        Action::Up => ek_core::tr("Folder nadrzędny", "Parent folder"),
        Action::Refresh => ek_core::tr("Odśwież", "Refresh"),
        Action::FocusPath => ek_core::tr("Edytuj ścieżkę", "Edit the path"),
        Action::FocusFilter => ek_core::tr("Filtruj", "Filter"),
        Action::SelectAll => ek_core::tr("Zaznacz wszystko", "Select all"),
        Action::ToggleHidden => ek_core::tr("Pokaż/ukryj ukryte pliki", "Show/hide hidden files"),
        Action::OpenSettings => ek_core::tr("Ustawienia", "Settings"),
        Action::ComputeSizes => ek_core::tr("Oblicz rozmiary folderów", "Calculate folder sizes"),
        Action::ReopenTab => ek_core::tr("Przywróć zamkniętą kartę", "Reopen closed tab"),
        Action::DuplicateTab => ek_core::tr("Duplikuj kartę", "Duplicate tab"),
        Action::ToggleDualPane => ek_core::tr("Dwa panele", "Two panes"),
        Action::CopyToOther => ek_core::tr("Kopiuj do drugiego panelu", "Copy to the other pane"),
        Action::MoveToOther => ek_core::tr("Przenieś do drugiego panelu", "Move to the other pane"),
        Action::GlobalSearch => ek_core::tr("Szukaj na całym komputerze", "Search the whole computer"),
        Action::Undo => ek_core::tr("Cofnij ostatnią operację", "Undo last operation"),
        Action::Redo => ek_core::tr("Ponów cofniętą operację", "Redo undone operation"),
        Action::CopyPath => ek_core::tr("Kopiuj ścieżkę", "Copy path"),
        Action::OpenTerminal => ek_core::tr("Otwórz terminal tutaj", "Open terminal here"),
        Action::DiskMap => ek_core::tr("Mapa rozmiarów folderu", "Folder size map"),
    }
}

/// GPUI keystroke string (`ctrl-shift-k`) for a key press, normalized. `None` for a bare
/// modifier press or an empty key.
pub fn keystroke_string(ctrl: bool, alt: bool, shift: bool, win: bool, func: bool, key: &str) -> Option<String> {
    let key = key.trim().to_lowercase();
    if key.is_empty() || matches!(key.as_str(), "shift" | "control" | "ctrl" | "alt" | "platform" | "function") {
        return None;
    }
    let mut s = String::new();
    for (on, m) in [(ctrl, "ctrl-"), (alt, "alt-"), (shift, "shift-"), (win, "win-"), (func, "fn-")] {
        if on {
            s.push_str(m);
        }
    }
    s.push_str(&key);
    Some(normalize(&s))
}

/// Keystroke as shown to the user: `ctrl-shift-k` → `Ctrl+Shift+K`.
fn pretty(keys: &str) -> String {
    keys.split(' ')
        .map(|stroke| {
            let (mods, key) = match stroke.strip_suffix("--") {
                Some(m) => (m, "-"),
                None => stroke.rsplit_once('-').unwrap_or(("", stroke)),
            };
            let mut parts: Vec<String> = mods
                .split('-')
                .filter(|m| !m.is_empty())
                .map(|m| match m {
                    "ctrl" => "Ctrl".to_string(),
                    "alt" => "Alt".to_string(),
                    "shift" => "Shift".to_string(),
                    "win" => "Win".to_string(),
                    "fn" => "Fn".to_string(),
                    o => o.to_string(),
                })
                .collect();
            let mut k = key.to_string();
            if let Some(first) = k.get(0..1) {
                k = first.to_uppercase() + &k[1..];
            }
            parts.push(k);
            parts.join("+")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

impl SettingsPage {
    fn start_capture(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        self.capture = Some(Capture { action, keys: None });
        self.capture_focus.focus(window, cx);
        cx.notify();
    }

    fn end_capture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.capture = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn apply_capture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Capture { action, keys: Some(keys) }) = self.capture.take() {
            self.edit(cx, |s| {
                s.keymap.rebind(action, &keys);
            });
        }
        self.end_capture(window, cx);
    }

    /// Keys pressed while recording. Workspace actions are not handled while the page is
    /// open, so every keystroke (even bound ones like Ctrl+C) arrives here.
    fn on_capture_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(cap) = self.capture.as_mut() else { return };
        cx.stop_propagation();
        if ev.is_held {
            return;
        }
        let k = &ev.keystroke;
        let m = &k.modifiers;
        let plain = !(m.control || m.alt || m.shift || m.platform || m.function);
        if plain && k.key == "escape" {
            self.end_capture(window, cx);
            return;
        }
        if plain && k.key == "enter" && cap.keys.is_some() {
            self.apply_capture(window, cx);
            return;
        }
        if let Some(keys) = keystroke_string(m.control, m.alt, m.shift, m.platform, m.function, &k.key) {
            cap.keys = Some(keys);
        }
        cx.notify();
    }

    pub(super) fn render_shortcuts(&mut self, s: &Settings, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut out: Vec<AnyElement> = Vec::new();
        out.push(heading(ek_core::tr("Skróty klawiszowe", "Keyboard shortcuts"), t));
        out.push(note(ek_core::tr("„Zmień”, naciśnij nową kombinację, potem Enter lub „Zatwierdź”. Esc anuluje.", "Press “Change”, the new combination, then Enter or “Confirm”. Esc cancels."), t));
        for (i, action) in Action::ALL.into_iter().enumerate() {
            let keys = s.keymap.keys_for(action);
            let shown = if keys.is_empty() { "—".to_string() } else { keys.iter().map(|k| pretty(k)).collect::<Vec<_>>().join(", ") };
            let capturing = self.capture.as_ref().filter(|c| c.action == action);
            let mut r = div()
                .flex()
                .items_center()
                .gap(t.spacing)
                .min_h(t.row_height * 1.2)
                .px(t.sp_half())
                .rounded(t.radius)
                .when(i % 2 == 1, |d| d.bg(t.bg_elevated))
                .child(div().w(px(240.)).flex_none().child(action_label(action)));
            match capturing {
                Some(cap) => {
                    let text = cap.keys.as_deref().map(pretty).unwrap_or_else(|| ek_core::tr("Naciśnij skrót…", "Press a shortcut…").into());
                    let conflict = cap.keys.as_deref().and_then(|k| s.keymap.conflict(k)).filter(|&a| a != action);
                    r = r
                        .child(
                            div()
                                .id("set-capture")
                                .track_focus(&self.capture_focus)
                                .on_key_down(cx.listener(Self::on_capture_key))
                                .w(px(180.))
                                .h(t.row_height)
                                .px(t.spacing)
                                .flex()
                                .items_center()
                                .rounded(t.radius)
                                .border_1()
                                .border_color(t.accent)
                                .bg(t.bg)
                                .child(text),
                        )
                        .child(
                            choice("set-capture-ok", ek_core::tr("Zatwierdź", "Confirm"), true, t)
                                .when(cap.keys.is_none(), |b| super::disabled(b))
                                .on_click(cx.listener(|p, _, w, cx| p.apply_capture(w, cx))),
                        )
                        .child(button("set-capture-cancel", ek_core::tr("Anuluj", "Cancel"), t).on_click(cx.listener(|p, _, w, cx| p.end_capture(w, cx))))
                        .when_some(conflict, |d, other| {
                            d.child(div().text_color(t.danger).child(ek_core::trf!("Zajęty przez: {} (zostanie mu odebrany)", "Used by: {} (it will lose it)", action_label(other))))
                        });
                }
                None => {
                    r = r
                        .child(div().w(px(180.)).flex_none().text_color(if keys.is_empty() { t.text_muted } else { t.text }).child(shown))
                        .child(
                            button(SharedString::from(format!("set-key-change-{i}")), ek_core::tr("Zmień", "Change"), t)
                                .aria_label(ek_core::trf!("Zmień skrót: {}", "Change shortcut: {}", action_label(action)))
                                .on_click(cx.listener(move |p, _, w, cx| p.start_capture(action, w, cx))),
                        )
                        .child({
                            let b = button(SharedString::from(format!("set-key-clear-{i}")), ek_core::tr("Wyczyść", "Clear"), t)
                                .aria_label(ek_core::trf!("Wyczyść skrót: {}", "Clear shortcut: {}", action_label(action)));
                            if keys.is_empty() {
                                super::disabled(b)
                            } else {
                                b.on_click(cx.listener(move |p, _, _, cx| p.edit(cx, |s| s.keymap.unbind(action))))
                            }
                        });
                }
            }
            out.push(r.into_any_element());
        }
        out.push(
            div()
                .pt(t.spacing)
                .child(button("set-keys-reset", ek_core::tr("Przywróć domyślne skróty", "Restore default shortcuts"), t).on_click(cx.listener(|p, _, w, cx| {
                    p.capture = None;
                    p.edit(cx, |s| s.keymap = Keymap::default());
                    p.focus.focus(w, cx);
                })))
                .into_any_element(),
        );
        div().flex().flex_col().gap(px(2.)).children(out).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ek_core::settings::Keymap;

    #[test]
    fn labels_are_distinct() {
        let mut seen = std::collections::HashSet::new();
        for a in Action::ALL {
            let l = action_label(a);
            assert!(!l.is_empty());
            assert!(seen.insert(l), "duplicate label {l}");
        }
    }

    #[test]
    fn keystrokes() {
        assert_eq!(keystroke_string(true, false, true, false, false, "K").as_deref(), Some("ctrl-shift-k"));
        assert_eq!(keystroke_string(false, false, false, false, false, "f2").as_deref(), Some("f2"));
        assert_eq!(keystroke_string(true, true, true, true, false, "-").as_deref(), Some("ctrl-alt-shift-win--"));
        assert_eq!(keystroke_string(true, false, false, false, false, ",").as_deref(), Some("ctrl-,"));
        assert_eq!(keystroke_string(false, false, true, false, false, "shift"), None);
        assert_eq!(keystroke_string(true, false, false, false, false, "control"), None);
        assert_eq!(keystroke_string(true, false, false, false, false, ""), None);
    }

    #[test]
    fn pretty_labels() {
        assert_eq!(pretty("ctrl-shift-k"), "Ctrl+Shift+K");
        assert_eq!(pretty("ctrl--"), "Ctrl+-");
        assert_eq!(pretty("f2"), "F2");
        assert_eq!(pretty("ctrl-k ctrl-s"), "Ctrl+K Ctrl+S");
    }

    #[test]
    fn captured_string_matches_keymap() {
        let k = keystroke_string(true, false, false, false, false, ",").unwrap();
        assert_eq!(Keymap::default().action_for(&k), Some(Action::OpenSettings));
        let k = keystroke_string(false, false, true, false, false, "delete").unwrap();
        assert_eq!(Keymap::default().action_for(&k), Some(Action::DeletePermanent));
    }
}
