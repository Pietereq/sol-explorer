//! Shared look for dialogs: dimmed backdrop, raised card, buttons.

use crate::a11y::Accessible;
use crate::anim;
use crate::theme::{Elevation, Raised, Tokens};
use gpui::{AnyElement, Div, ElementId, IntoElement, ParentElement, Pixels, Stateful, Styled, div, prelude::*, px};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Btn {
    Primary,
    Danger,
    Plain,
}

pub fn button(id: impl Into<ElementId>, label: impl Into<gpui::SharedString>, kind: Btn, t: &Tokens) -> Stateful<Div> {
    let label = label.into();
    div()
        .id(id)
        .control(gpui::Role::Button, label.clone(), t)
        .px(t.spacing * 1.5)
        .py(t.sp_half())
        .rounded(t.radius)
        .cursor_pointer()
        .flex_none()
        .when(kind == Btn::Primary, |d| d.bg(t.accent).text_color(t.accent_text))
        .when(kind == Btn::Danger, |d| d.bg(t.danger).text_color(t.accent_text))
        .when(kind == Btn::Plain, |d| d.bg(t.hover))
        .when(t.glass, |d| d.border_1().border_color(t.highlight))
        .hover(|s| s.opacity(0.9))
        .child(label)
}

/// Small text button for rows (no background until hovered).
pub fn link(id: impl Into<ElementId>, label: impl Into<gpui::SharedString>, t: &Tokens) -> Stateful<Div> {
    let label = label.into();
    div()
        .id(id)
        .control(gpui::Role::Button, label.clone(), t)
        .px_1()
        .rounded(t.radius / 2.)
        .cursor_pointer()
        .text_color(t.text_muted)
        .hover(|s| s.bg(t.hover).text_color(t.text))
        .child(label)
}

/// Card on a dimmed backdrop. `key` restarts the open animation when it changes;
/// `says` is what a screen reader announces.
pub fn modal(name: &'static str, key: u64, width: Pixels, t: &Tokens, says: impl Into<gpui::SharedString>, body: impl IntoElement) -> AnyElement {
    let card = div()
        .id(gpui::SharedString::from(format!("{name}-card")))
        .says(gpui::Role::Dialog, says)
        .w(width)
        .max_h(gpui::relative(0.85))
        .overflow_y_scroll()
        .p(t.spacing * 2.)
        .rounded(t.radius * 1.5)
        .bg(t.bg_elevated)
        .border_1()
        .raised(t, Elevation::High)
        .flex()
        .flex_col()
        .gap(t.spacing * 1.5)
        // Clicks inside the card never reach the root (which closes menus).
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(body);
    let card = anim::enter(card, anim::id(name, key), t, anim::DIALOG, |d, v| d.mt(px(-anim::remaining(v, 10.))).opacity(anim::fade(v, 0.2)));
    let scrim = div().absolute().inset_0().bg(gpui::black().opacity(0.35)).flex().items_center().justify_center().child(card);
    anim::enter(scrim, anim::id(name, key ^ 1), t, anim::DIALOG, |d, v| d.bg(gpui::black().opacity(0.35 * v)))
}

/// Dialog title line.
pub fn title(text: impl Into<gpui::SharedString>, t: &Tokens) -> Div {
    div().text_size(t.font_size * 1.15).font_weight(gpui::FontWeight::SEMIBOLD).child(text.into())
}

/// Right-aligned row of buttons.
pub fn actions() -> Div {
    div().flex().justify_end().gap(px(8.)).flex_wrap()
}
