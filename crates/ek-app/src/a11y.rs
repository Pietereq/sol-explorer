//! What screen readers (Narrator, NVDA) hear, and reaching controls with Tab.

use crate::theme::Tokens;
use ek_core::tr;
use gpui::{BoxShadow, Role, SharedString, Toggled, prelude::*, px};

pub trait Accessible: StatefulInteractiveElement + Styled + Sized {
    /// Name and kind of an element.
    fn says(self, role: Role, label: impl Into<SharedString>) -> Self {
        self.role(role).aria_label(label)
    }

    /// Something to press: also reachable with Tab and pressed with Enter or Space.
    /// A mouse press leaves the focus where it was (usually the file list).
    fn control(self, role: Role, label: impl Into<SharedString>, t: &Tokens) -> Self {
        let ring = t.accent;
        self.says(role, label)
            .focusable()
            .tab_index(0)
            .focus_visible(move |s| s.shadow(vec![BoxShadow::new(px(0.), px(0.), ring).spread_radius(px(2.))]))
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
    }
}

impl<E: StatefulInteractiveElement + Styled> Accessible for E {}

pub fn toggled(on: bool) -> Toggled {
    if on { Toggled::True } else { Toggled::False }
}

/// Names of the buttons that show only an icon.
pub fn icon_button_name(id: &str) -> &'static str {
    match id {
        "tb-back" => tr("Wstecz", "Back"),
        "tb-fwd" => tr("Dalej", "Forward"),
        "tb-up" => tr("Do góry", "Up"),
        "tb-refresh" => tr("Odśwież", "Refresh"),
        "cb-cut" => tr("Wytnij", "Cut"),
        "cb-copy" => tr("Kopiuj", "Copy"),
        "cb-paste" => tr("Wklej", "Paste"),
        "cb-rename" => tr("Zmień nazwę", "Rename"),
        "cb-delete" => tr("Usuń", "Delete"),
        "cb-more" | "tb-more" => tr("Więcej", "More"),
        "tb-sort" => tr("Sortuj", "Sort"),
        "tb-view" => tr("Wyświetl", "View"),
        "win-min" => tr("Minimalizuj", "Minimize"),
        "win-max" => tr("Maksymalizuj", "Maximize"),
        "win-close" => tr("Zamknij", "Close"),
        _ => "",
    }
}
