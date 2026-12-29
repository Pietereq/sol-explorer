//! Colour tags in the UI: dots next to names, a tinted folder icon, the colour row in
//! the context menu and the "Tagi" list in the sidebar.
use crate::a11y::{Accessible, toggled};
use crate::assets::icon;
use crate::theme::Tokens;
use crate::workspace::Workspace;
use ek_core::labels::TagColor;
use ek_core::virt::Virtual;
use ek_core::Entry;
use gpui::{AnyElement, App, Context, Hsla, Pixels, SharedString, div, prelude::*, px, rgb};
use std::path::PathBuf;

pub fn tag_color(c: TagColor) -> Hsla {
    rgb(c.rgb()).into()
}

/// Small overlapping dots, one per tag (nothing when untagged).
pub fn tag_dots(tags: &[TagColor], size: Pixels, t: &Tokens) -> Option<AnyElement> {
    if tags.is_empty() {
        return None;
    }
    let mut row = div().flex().flex_none().items_center();
    for (i, c) in tags.iter().enumerate() {
        row = row.child(
            div()
                .size(size)
                .rounded_full()
                .bg(tag_color(*c))
                .border_1()
                .border_color(t.bg)
                .when(i > 0, |d| d.ml(-size * 0.35)),
        );
    }
    Some(row.into_any_element())
}

impl Workspace {
    /// The item's icon; a tagged folder gets a folder icon in its first tag's colour.
    pub fn entry_icon(&self, e: &Entry, size: Pixels, t: &Tokens, cx: &mut App) -> AnyElement {
        match self.labels.tags(&e.path).first() {
            Some(c) if e.is_dir() => icon("folder", size, tag_color(*c)).into_any_element(),
            _ => crate::icons::icon(e, size, t, cx),
        }
    }

    pub fn entry_dots(&self, e: &Entry, t: &Tokens) -> Option<AnyElement> {
        tag_dots(self.labels.tags(&e.path), px(9.), t)
    }

    /// "Tag:" row of colour buttons for the context menu; a ring marks tags every item has.
    pub fn render_tag_row(&self, paths: Vec<PathBuf>, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let any_tagged = paths.iter().any(|p| !self.labels.tags(p).is_empty());
        let mut row = div().px(t.spacing).h(t.row_height).flex().items_center().gap(px(6.)).child(div().mr(px(4.)).child("Tag"));
        for c in TagColor::ALL {
            let on = !paths.is_empty() && paths.iter().all(|p| self.labels.tags(p).contains(&c));
            let p = paths.clone();
            row = row.child(
                div()
                    .id(SharedString::from(format!("tag-{c:?}")))
                    .control(gpui::Role::CheckBox, format!("Tag: {}", c.label()), t)
                    .aria_toggled(toggled(on))
                    .size(px(16.))
                    .rounded_full()
                    .bg(tag_color(c))
                    .cursor_pointer()
                    .border_2()
                    .border_color(if on { t.text } else { tag_color(c) })
                    .hover(|s| s.border_color(t.text))
                    .tooltip(move |_, cx| crate::jobs_panel::tooltip(c.label(), cx))
                    .on_click(cx.listener(move |ws, _, _, cx| {
                        ws.menu = None;
                        ws.toggle_tag(&p, c, cx);
                    })),
            );
        }
        if any_tagged {
            row = row.child(
                div()
                    .id("tag-clear")
                    .control(gpui::Role::Button, ek_core::tr("Usuń tagi", "Remove tags"), t)
                    .ml(px(2.))
                    .cursor_pointer()
                    .rounded(t.radius / 2.)
                    .hover(|s| s.bg(t.hover))
                    .child(icon("x", px(14.), t.text_muted))
                    .tooltip(|_, cx| crate::jobs_panel::tooltip(ek_core::tr("Usuń tagi", "Remove tags"), cx))
                    .on_click(cx.listener(move |ws, _, _, cx| {
                        ws.menu = None;
                        ws.clear_tags(&paths, cx);
                    })),
            );
        }
        row.into_any_element()
    }

    /// Sidebar entries: one per tag in use, opening the list of items with it.
    pub fn render_tag_places(&self, t: &Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let current = self.current_dir();
        self.labels
            .used()
            .into_iter()
            .map(|c| {
                let path = Virtual::Tag(c).to_path();
                let active = current == path;
                let count = self.labels.tagged(c).len();
                div()
                    .id(SharedString::from(format!("side-tag-{c:?}")))
                    .control(gpui::Role::Link, format!("Tag: {}, {count}", c.label()), t)
                    .aria_selected(active)
                    .mx(t.sp_half())
                    .px(t.spacing)
                    .h(t.row_height)
                    .flex()
                    .items_center()
                    .gap(t.spacing)
                    .rounded(t.radius)
                    .cursor_pointer()
                    .when(active, |d| d.bg(t.selection))
                    .when(!active, |d| d.hover(|s| s.bg(t.hover)))
                    .child(div().size(px(11.)).mx(px(2.5)).rounded_full().bg(tag_color(c)))
                    .child(div().flex_1().truncate().child(c.label()))
                    .child(div().text_color(t.text_muted).text_size(t.font_size * 0.85).child(count.to_string()))
                    .on_click(cx.listener(move |ws, _, _, cx| ws.navigate(path.clone(), cx)))
                    .into_any_element()
            })
            .collect()
    }
}
