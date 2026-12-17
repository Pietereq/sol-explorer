//! Sidebar: vertical tabs, favorites, drives, recent — order and visibility from the layout.
use crate::platform;
use crate::theme::{Tokens, tokens};
use crate::workspace::Workspace;
use ek_core::format_size;
use ek_core::settings::SidebarSection;
use gpui::{AnyElement, Context, MouseButton, SharedString, Window, div, prelude::*, px, relative};
use std::path::PathBuf;

fn section_title(title: &str, t: &Tokens) -> impl IntoElement {
    div()
        .px(t.spacing)
        .pt(t.spacing * 1.5)
        .pb(t.sp_half())
        .text_size(t.font_size * 0.85)
        .text_color(t.text_muted)
        .child(title.to_string())
}

impl Workspace {
    fn place_item(&self, id: SharedString, label: String, path: PathBuf, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let active = self.current_dir() == path;
        let p2 = path.clone();
        div()
            .id(id)
            .mx(t.sp_half())
            .px(t.sp_half() * 1.5)
            .h(t.row_height)
            .flex()
            .items_center()
            .rounded(t.radius)
            .cursor_pointer()
            .truncate()
            .when(active, |d| d.bg(t.selection))
            .when(!active, |d| d.hover(|s| s.bg(t.hover)))
            .child(label)
            .on_click(cx.listener(move |ws, _, _, cx| ws.navigate(path.clone(), cx)))
            .on_mouse_down(MouseButton::Middle, cx.listener(move |ws, _, _, cx| ws.open_tab(p2.clone(), cx)))
            .into_any_element()
    }

    fn render_tabs(&self, t: &Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let active = self.active_id();
        let mut out: Vec<AnyElement> = self
            .tabs
            .tabs
            .iter()
            .map(|tab| {
                let id = tab.id;
                let name = platform::display_name(tab.history.current());
                let is_active = id == active;
                div()
                    .id(SharedString::from(format!("tab-{id}")))
                    .group("tab")
                    .mx(t.sp_half())
                    .px(t.sp_half() * 1.5)
                    .h(t.row_height)
                    .flex()
                    .items_center()
                    .gap(t.sp_half())
                    .rounded(t.radius)
                    .cursor_pointer()
                    .when(is_active, |d| d.bg(t.bg_elevated).border_1().border_color(t.border))
                    .when(!is_active, |d| d.hover(|s| s.bg(t.hover)))
                    .child(div().flex_1().truncate().child(name))
                    .when(self.tabs.tabs.len() > 1, |d| {
                        d.child(
                            div()
                                .id(SharedString::from(format!("tab-close-{id}")))
                                .invisible()
                                .group_hover("tab", |s| s.visible())
                                .px_1()
                                .rounded(t.radius / 2.)
                                .text_color(t.text_muted)
                                .hover(|s| s.bg(t.hover).text_color(t.text))
                                .child("×")
                                .on_click(cx.listener(move |ws, _, _, cx| {
                                    cx.stop_propagation();
                                    ws.close_tab(id, cx)
                                })),
                        )
                    })
                    .on_click(cx.listener(move |ws, _, _, cx| ws.activate_tab(id, cx)))
                    .on_mouse_down(MouseButton::Middle, cx.listener(move |ws, _, _, cx| ws.close_tab(id, cx)))
                    .into_any_element()
            })
            .collect();
        out.push(
            div()
                .id("tab-new")
                .mx(t.sp_half())
                .px(t.sp_half() * 1.5)
                .h(t.row_height)
                .flex()
                .items_center()
                .rounded(t.radius)
                .cursor_pointer()
                .text_color(t.text_muted)
                .hover(|s| s.bg(t.hover).text_color(t.text))
                .child("+  Nowa karta")
                .on_click(cx.listener(|ws, _, _, cx| {
                    let p = ws.current_dir();
                    ws.open_tab(p, cx)
                }))
                .into_any_element(),
        );
        out
    }

    fn render_drives(&self, t: &Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = vec![self.place_item("this-pc".into(), "Ten komputer".into(), PathBuf::new(), t, cx)];
        for (i, d) in self.drives.iter().enumerate() {
            let label = if d.label.is_empty() {
                d.root.to_string_lossy().into_owned()
            } else {
                format!("{} ({})", d.label, d.root.to_string_lossy().trim_end_matches('\\'))
            };
            let used = if d.total > 0 { 1.0 - d.free as f32 / d.total as f32 } else { 0.0 };
            let bar_color = if used > 0.9 { t.danger } else { t.accent };
            let path = d.root.clone();
            out.push(
                div()
                    .id(SharedString::from(format!("drive-{i}")))
                    .mx(t.sp_half())
                    .px(t.sp_half() * 1.5)
                    .py(t.sp_half())
                    .flex()
                    .flex_col()
                    .gap_1()
                    .rounded(t.radius)
                    .cursor_pointer()
                    .when(self.current_dir() == path, |d| d.bg(t.selection))
                    .hover(|s| s.bg(t.hover))
                    .child(div().truncate().child(label))
                    .when(d.total > 0, |el| {
                        el.child(div().h(px(4.)).w_full().rounded_full().bg(t.border).child(
                            div().h_full().w(relative(used)).rounded_full().bg(bar_color),
                        ))
                        .child(
                            div()
                                .text_size(t.font_size * 0.8)
                                .text_color(t.text_muted)
                                .child(format!("{} wolne z {}", format_size(d.free), format_size(d.total))),
                        )
                    })
                    .on_click(cx.listener(move |ws, _, _, cx| ws.navigate(path.clone(), cx)))
                    .into_any_element(),
            );
        }
        out
    }

    pub fn render_sidebar(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let mut col = div()
            .id("sidebar")
            .flex()
            .flex_col()
            .flex_none()
            .w(px(self.settings.layout.sidebar_width))
            .h_full()
            .overflow_y_scroll()
            .pb(t.spacing)
            .bg(t.sidebar)
            .border_color(t.border);
        col = match self.settings.layout.sidebar_side {
            ek_core::settings::Side::Left => col.border_r_1(),
            ek_core::settings::Side::Right => col.border_l_1(),
        };
        for s in self.settings.layout.sidebar_sections.clone() {
            match s {
                SidebarSection::Tabs => {
                    col = col.child(section_title("Karty", &t)).children(self.render_tabs(&t, cx));
                }
                SidebarSection::Favorites => {
                    col = col.child(section_title("Ulubione", &t));
                    for (i, f) in self.settings.favorites.clone().into_iter().enumerate() {
                        col = col.child(self.place_item(format!("fav-{i}").into(), platform::display_name(&f), f, &t, cx));
                    }
                }
                SidebarSection::Drives => {
                    col = col.child(section_title("Dyski", &t)).children(self.render_drives(&t, cx));
                }
                SidebarSection::Recent => {
                    let items: Vec<PathBuf> = self.recent.items().iter().take(8).cloned().collect();
                    if !items.is_empty() {
                        col = col.child(section_title("Ostatnie", &t));
                        for (i, p) in items.into_iter().enumerate() {
                            col = col.child(self.place_item(format!("recent-{i}").into(), platform::display_name(&p), p, &t, cx));
                        }
                    }
                }
            }
        }
        col
    }
}
