//! Sidebar: vertical tabs, favorites (tiles or list), drives, recent — order and visibility
//! from the layout; settings button pinned at the bottom.
use crate::a11y::Accessible;
use crate::assets::icon;
use crate::platform;
use crate::theme::{Raised, Tokens, tokens};
use crate::workspace::Workspace;
use ek_core::format_size;
use ek_core::settings::{FavoritesStyle, SidebarSection, TabsPosition};
use gpui::{AnyElement, Context, ExternalPaths, Hsla, MouseButton, SharedString, Stateful, Div, Window, div, prelude::*, px, relative, rgb};
use std::path::{Path, PathBuf};

/// Icon and color for well-known folders (colored like Windows' own), else a plain folder.
pub fn folder_look(p: &Path, t: &Tokens) -> (&'static str, Hsla) {
    let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    match name.as_str() {
        "desktop" => ("monitor", rgb(0x3b8eea).into()),
        "downloads" => ("download", rgb(0x2fa36b).into()),
        "documents" => ("file-text", rgb(0x4f7fd9).into()),
        "pictures" => ("image", rgb(0xd8508f).into()),
        "music" => ("music", rgb(0xe8743b).into()),
        "videos" => ("video", rgb(0x8d5fd3).into()),
        _ => ("folder", t.accent),
    }
}

fn section_title(title: &str, ic: &'static str, t: &Tokens) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(t.sp_half())
        .px(t.spacing * 1.25)
        .pt(t.spacing * 1.5)
        .pb(t.sp_half())
        .text_size(t.font_size * 0.85)
        .text_color(t.text_muted)
        .child(icon(ic, px(13.), t.text_muted))
        .child(title.to_string())
}

impl Workspace {
    /// Files dragged onto a sidebar item (tab, favorite, drive) are copied/moved into its folder
    /// with Explorer's rules (same drive = move, other drive = copy, Ctrl/Shift override).
    fn drop_target(&self, el: Stateful<Div>, target: PathBuf, t: &Tokens, cx: &mut Context<Self>) -> Stateful<Div> {
        if target.as_os_str().is_empty() {
            return el;
        }
        let accent = t.accent;
        let sel = t.selection;
        el.drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(sel).border_1().border_color(accent))
            .on_drop(cx.listener(move |ws, ev: &ExternalPaths, w, cx| {
                cx.stop_propagation();
                ws.handle_drop(ev.paths().to_vec(), target.clone(), w, cx)
            }))
    }

    fn place_item(&self, id: SharedString, label: String, ic: &'static str, color: Hsla, path: PathBuf, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let active = self.current_dir() == path;
        let p2 = path.clone();
        let el = div()
            .id(id)
            .control(gpui::Role::Link, label.clone(), t)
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
            .child(icon(ic, px(16.), color))
            .child(div().flex_1().truncate().child(label))
            .on_click(cx.listener({
                let path = path.clone();
                move |ws, _, _, cx| ws.navigate(path.clone(), cx)
            }))
            .on_mouse_down(MouseButton::Middle, cx.listener(move |ws, _, _, cx| ws.open_tab(p2.clone(), cx)));
        self.drop_target(el, path, t, cx).into_any_element()
    }

    fn render_favorite_tiles(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let current = self.current_dir();
        let mut grid = div().px(t.sp_half()).flex().flex_wrap();
        for (i, f) in self.settings.favorites.clone().into_iter().enumerate() {
            let (ic, color) = folder_look(&f, t);
            let active = current == f;
            let label = platform::display_name(&f);
            let p2 = f.clone();
            let nav = f.clone();
            let tile = div()
                .id(SharedString::from(format!("fav-{i}")))
                .control(gpui::Role::Link, label.clone(), t)
                .aria_selected(active)
                .w(relative(1. / 3.))
                .py(t.sp_half())
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.))
                .rounded(t.radius)
                .cursor_pointer()
                .when(active, |d| d.bg(t.selection))
                .when(!active, |d| d.hover(|s| s.bg(t.hover)))
                .child(
                    div()
                        .size(px(30.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(t.radius)
                        .bg(color.opacity(if t.dark { 0.18 } else { 0.13 }))
                        .child(icon(ic, px(17.), color)),
                )
                .child(div().w_full().px_1().text_center().truncate().text_size(t.font_size * 0.82).child(label))
                .on_click(cx.listener(move |ws, _, _, cx| ws.navigate(nav.clone(), cx)))
                .on_mouse_down(MouseButton::Middle, cx.listener(move |ws, _, _, cx| ws.open_tab(p2.clone(), cx)));
            grid = grid.child(self.drop_target(tile, f, t, cx));
        }
        grid.into_any_element()
    }

    fn render_tabs(&self, t: &Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let active = self.active_id();
        let tabs: Vec<(u64, PathBuf)> = self.tabs.tabs.iter().map(|tab| (tab.id, tab.history.current().to_path_buf())).collect();
        let mut out: Vec<AnyElement> = tabs
            .into_iter()
            .map(|(id, dir)| {
                let name = platform::display_name(&dir);
                let (ic, color) = if dir.as_os_str().is_empty() { ("monitor", t.text_muted) } else { folder_look(&dir, t) };
                let is_active = id == active;
                let el = div()
                    .id(SharedString::from(format!("tab-{id}")))
                    .control(gpui::Role::Tab, name.clone(), t)
                    .aria_selected(is_active)
                    .group("tab")
                    .mx(t.sp_half())
                    .px(t.spacing)
                    .h(t.row_height)
                    .flex()
                    .items_center()
                    .gap(t.spacing)
                    .rounded(t.radius)
                    .cursor_pointer()
                    .when(is_active, |d| d.bg(t.bg_elevated).border_1().raised(t, crate::theme::Elevation::Low))
                    .when(!is_active, |d| d.hover(|s| s.bg(t.hover)))
                    .child(icon(ic, px(15.), color))
                    .child(div().flex_1().truncate().child(name))
                    .when(self.tabs.tabs.len() > 1, |d| {
                        d.child(
                            div()
                                .id(SharedString::from(format!("tab-close-{id}")))
                                .says(gpui::Role::Button, ek_core::tr("Zamknij kartę", "Close tab"))
                                .invisible()
                                .group_hover("tab", |s| s.visible())
                                .rounded(t.radius / 2.)
                                .hover(|s| s.bg(t.hover))
                                .child(icon("x", px(13.), t.text_muted))
                                .on_click(cx.listener(move |ws, _, _, cx| {
                                    cx.stop_propagation();
                                    ws.close_tab(id, cx)
                                })),
                        )
                    })
                    .on_click(cx.listener(move |ws, _, _, cx| ws.activate_tab(id, cx)))
                    .on_mouse_down(MouseButton::Middle, cx.listener(move |ws, _, _, cx| ws.close_tab(id, cx)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |ws, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            ws.open_dropdown_at(crate::commandbar::DropdownKind::Tab(id), ev.position, cx);
                        }),
                    );
                // Drop files on a tab = copy/move them into that tab's folder.
                self.drop_target(el, dir, t, cx).into_any_element()
            })
            .collect();
        out.push(
            div()
                .id("tab-new")
                .control(gpui::Role::Button, ek_core::tr("Nowa karta", "New tab"), t)
                .mx(t.sp_half())
                .px(t.spacing)
                .h(t.row_height)
                .flex()
                .items_center()
                .gap(t.spacing)
                .rounded(t.radius)
                .cursor_pointer()
                .text_color(t.text_muted)
                .hover(|s| s.bg(t.hover).text_color(t.text))
                .child(icon("plus", px(15.), t.text_muted))
                .child(ek_core::tr("Nowa karta", "New tab"))
                .on_click(cx.listener(|ws, _, _, cx| {
                    let p = ws.current_dir();
                    ws.open_tab(p, cx)
                }))
                .into_any_element(),
        );
        out
    }

    fn render_drives(&self, t: &Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = vec![self.place_item("this-pc".into(), ek_core::tr("Ten komputer", "This PC").into(), "monitor", t.text_muted, PathBuf::new(), t, cx)];
        for (i, d) in self.drives.iter().enumerate() {
            let label = if d.label.is_empty() {
                d.root.to_string_lossy().into_owned()
            } else {
                format!("{} ({})", d.label, d.root.to_string_lossy().trim_end_matches('\\'))
            };
            let used = if d.total > 0 { 1.0 - d.free as f32 / d.total as f32 } else { 0.0 };
            let bar_color = if used > 0.9 { t.danger } else { t.accent };
            let ic = match d.kind {
                ek_core::DriveKind::Removable => "usb",
                ek_core::DriveKind::Network => "network",
                _ => "hard-drive",
            };
            let path = d.root.clone();
            let drop_path = d.root.clone();
            let tree_on = self.settings.layout.folder_tree;
            let expanded = tree_on && self.tree.is_expanded(&d.root);
            let toggle = d.root.clone();
            let el = div()
                    .id(SharedString::from(format!("drive-{i}")))
                    .control(gpui::Role::Link, if d.total > 0 { ek_core::trf!("{label}, {} wolne z {}", "{label}, {} free of {}", format_size(d.free), format_size(d.total)) } else { label.clone() }, t)
                    .aria_selected(self.current_dir() == path)
                    .mx(t.sp_half())
                    .px(t.spacing)
                    .py(t.sp_half())
                    .flex()
                    .gap(t.spacing)
                    .rounded(t.radius)
                    .cursor_pointer()
                    .when(self.current_dir() == path, |d| d.bg(t.selection))
                    .hover(|s| s.bg(t.hover))
                    .when(tree_on, |el| {
                        el.ml(-px(6.)).child(
                            div()
                                .id(SharedString::from(format!("drive-chev-{i}")))
                                .says(gpui::Role::Button, ek_core::tr("Rozwiń lub zwiń", "Expand or collapse"))
                                .aria_expanded(expanded)
                                .mt(px(2.))
                                .size(px(16.))
                                .flex()
                                .flex_none()
                                .items_center()
                                .justify_center()
                                .rounded(t.radius / 2.)
                                .hover(|s| s.bg(t.hover))
                                .child(icon(if expanded { "chevron-down" } else { "chevron-right" }, px(12.), t.text_muted))
                                .on_click(cx.listener(move |ws, _, _, cx| {
                                    ws.tree.toggle(&toggle);
                                    cx.stop_propagation();
                                    cx.notify();
                                })),
                        )
                    })
                    .child(div().pt(px(2.)).child(icon(ic, px(16.), t.text_muted)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(div().truncate().child(label))
                            .when(d.total > 0, |el| {
                                el.child(div().h(px(4.)).w_full().rounded_full().bg(t.border).child(
                                    div().h_full().w(relative(used)).rounded_full().bg(bar_color),
                                ))
                                .child(
                                    div()
                                        .text_size(t.font_size * 0.8)
                                        .text_color(t.text_muted)
                                        .child(ek_core::trf!("{} wolne z {}", "{} free of {}", format_size(d.free), format_size(d.total))),
                                )
                            }),
                    )
                    .on_click(cx.listener(move |ws, _, _, cx| ws.navigate(path.clone(), cx)));
            out.push(self.drop_target(el, drop_path, t, cx).into_any_element());
            if expanded {
                out.extend(self.tree_rows(&d.root, t, cx));
            }
        }
        out
    }

    pub fn render_sidebar(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        if self.settings.layout.folder_tree {
            self.update_tree(cx);
        }
        let card = self.settings.appearance.content_style == ek_core::settings::ContentStyle::Card;
        let mut col = div()
            .id("sidebar-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .pb(t.spacing);
        for s in self.settings.layout.sidebar_sections.clone() {
            match s {
                SidebarSection::Tabs if self.settings.layout.tabs_position == TabsPosition::InList => {
                    col = col.child(section_title(ek_core::tr("Karty", "Tabs"), "layers", &t)).children(self.render_tabs(&t, cx));
                }
                SidebarSection::Tabs => {}
                SidebarSection::Favorites => {
                    col = col.child(section_title(ek_core::tr("Ulubione", "Favorites"), "star", &t));
                    if self.settings.appearance.favorites_style == FavoritesStyle::Tiles {
                        col = col.child(self.render_favorite_tiles(&t, cx));
                    } else {
                        for (i, f) in self.settings.favorites.clone().into_iter().enumerate() {
                            let (ic, color) = folder_look(&f, &t);
                            col = col.child(self.place_item(format!("fav-{i}").into(), platform::display_name(&f), ic, color, f, &t, cx));
                        }
                    }
                }
                SidebarSection::Drives => {
                    if !self.labels.is_empty() {
                        col = col.child(section_title(ek_core::tr("Tagi", "Tags"), "tag", &t)).children(self.render_tag_places(&t, cx));
                    }
                    col = col.child(section_title(ek_core::tr("Dyski", "Drives"), "hard-drive", &t)).children(self.render_drives(&t, cx));
                }
                SidebarSection::Recent => {
                    let items: Vec<PathBuf> = self.recent.items().iter().take(8).cloned().collect();
                    if !items.is_empty() {
                        col = col.child(section_title(ek_core::tr("Ostatnie", "Recent"), "clock", &t));
                        for (i, p) in items.into_iter().enumerate() {
                            let (ic, color) = folder_look(&p, &t);
                            col = col.child(self.place_item(format!("recent-{i}").into(), platform::display_name(&p), ic, color, p, &t, cx));
                        }
                    }
                }
            }
        }
        let tabs_el = if self.settings.layout.tabs_position == TabsPosition::Bottom { self.render_tabs(&t, cx) } else { vec![] };
        let mut side = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(self.settings.layout.sidebar_width))
            .h_full()
            // In card style the sidebar sits on the window chrome; flat style keeps a divider.
            .when(!card, |d| d.bg(t.sidebar).border_color(t.border))
            .child(col)
            .when(self.settings.layout.tabs_position == TabsPosition::Bottom, |d| {
                // Tabs pinned at the bottom (Arke-like): favorites stay on top.
                d.child(
                    div()
                        .id("sidebar-tabs-bottom")
                        .flex()
                        .flex_col()
                        .flex_none()
                        .max_h(relative(0.45))
                        .overflow_y_scroll()
                        .border_t_1()
                        .border_color(t.border)
                        .child(section_title(ek_core::tr("Karty", "Tabs"), "layers", &t))
                        .children(tabs_el),
                )
            })
            .child(
                div()
                    .id("sidebar-settings")
                    .control(gpui::Role::Button, ek_core::tr("Ustawienia", "Settings"), &t)
                    .m(t.sp_half())
                    .px(t.spacing)
                    .h(t.row_height)
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(t.spacing)
                    .rounded(t.radius)
                    .cursor_pointer()
                    .text_color(t.text_muted)
                    .hover(|s| s.bg(t.hover).text_color(t.text))
                    .child(icon("settings", px(16.), t.text_muted))
                    .child(ek_core::tr("Ustawienia", "Settings"))
                    .on_click(cx.listener(|ws, _, w, cx| ws.toggle_settings(w, cx))),
            );
        if !card {
            side = match self.settings.layout.sidebar_side {
                ek_core::settings::Side::Left => side.border_r_1(),
                ek_core::settings::Side::Right => side.border_l_1(),
            };
        }
        side
    }
}

// ---------- folder tree under the drives ----------

impl Workspace {
    /// Follow the current folder and list whatever the open branches still need.
    fn update_tree(&mut self, cx: &mut Context<Self>) {
        let cur = self.current_dir();
        let follow = if ek_core::virt::is_virtual(&cur) { PathBuf::new() } else { cur };
        self.tree.reveal(Path::new(""), &follow);
        let roots: Vec<PathBuf> = self.drives.iter().map(|d| d.root.clone()).filter(|r| self.tree.is_expanded(r)).collect();
        let show_hidden = self.settings.show_hidden;
        for r in roots {
            for dir in self.tree.needs_load(&r) {
                if !self.tree_loading.insert(dir.clone()) {
                    continue;
                }
                let task = cx.background_spawn({
                    let dir = dir.clone();
                    async move { subfolders(&dir, show_hidden) }
                });
                self._bg.push(cx.spawn(async move |this, cx| {
                    let kids = task.await;
                    let _ = this.update(cx, |ws, cx| {
                        ws.tree_loading.remove(&dir);
                        ws.tree.set_children(&dir, kids);
                        cx.notify();
                    });
                }));
            }
        }
    }

    fn tree_rows(&self, root: &Path, t: &Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let current = self.current_dir();
        let mut out = Vec::new();
        if self.tree_loading.contains(root) && self.tree.rows(root).is_empty() {
            return out;
        }
        for (i, r) in self.tree.rows(root).into_iter().enumerate() {
            let active = current == r.path;
            let name = r.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let (ic, color) = folder_look(&r.path, t);
            let tag = self.labels.tags(&r.path).first().map(|c| crate::tags::tag_color(*c));
            let toggle = r.path.clone();
            let nav = r.path.clone();
            let mid = r.path.clone();
            let chevron = div()
                .id(SharedString::from(format!("tree-chev-{}-{i}", root.display())))
                .size(px(16.))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .rounded(t.radius / 2.)
                .when(!r.leaf, |d| {
                    d.hover(|s| s.bg(t.hover))
                        .child(icon(if r.expanded { "chevron-down" } else { "chevron-right" }, px(12.), t.text_muted))
                        .on_click(cx.listener(move |ws, _, _, cx| {
                            ws.tree.toggle(&toggle);
                            cx.stop_propagation();
                            cx.notify();
                        }))
                });
            let el = div()
                .id(SharedString::from(format!("tree-{}-{i}", root.display())))
                .control(gpui::Role::TreeItem, name.clone(), t)
                .aria_level(r.depth + 1)
                .aria_selected(active)
                .when(!r.leaf, |d| d.aria_expanded(r.expanded))
                .mx(t.sp_half())
                .pl(t.spacing + px(14. * (r.depth + 1) as f32))
                .pr(t.spacing)
                .h(t.row_height * 0.9)
                .flex()
                .items_center()
                .gap(px(4.))
                .rounded(t.radius)
                .cursor_pointer()
                .when(active, |d| d.bg(t.selection))
                .when(!active, |d| d.hover(|s| s.bg(t.hover)))
                .child(chevron)
                .child(icon(ic, px(15.), tag.unwrap_or(color)))
                .child(div().flex_1().truncate().ml(px(2.)).child(name))
                .on_click(cx.listener(move |ws, _, _, cx| ws.navigate(nav.clone(), cx)))
                .on_mouse_down(MouseButton::Middle, cx.listener(move |ws, _, _, cx| ws.open_tab(mid.clone(), cx)));
            out.push(self.drop_target(el, r.path, t, cx).into_any_element());
        }
        out
    }
}

/// Subfolders of `dir` (no links, hidden ones only when shown), for the tree.
fn subfolders(dir: &Path, show_hidden: bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let cancel = ek_core::CancelToken::new();
    ek_core::list_dir(dir, 4096, &cancel, &mut |ev| {
        if let ek_core::ListEvent::Batch(b) = ev {
            out.extend(b.into_iter().filter(|e| e.is_dir() && (show_hidden || !(e.hidden || e.system))).map(|e| e.path.to_path_buf()));
        }
    });
    out
}

#[cfg(test)]
mod tree_tests {
    use super::subfolders;

    #[test]
    fn subfolders_lists_only_visible_folders() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("b")).unwrap();
        std::fs::create_dir(d.path().join("a")).unwrap();
        #[cfg(unix)]
        std::fs::create_dir(d.path().join(".ukryty")).unwrap();
        std::fs::write(d.path().join("plik.txt"), b"x").unwrap();
        let mut got: Vec<String> = subfolders(d.path(), false).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        got.sort();
        assert_eq!(got, ["a", "b"]);
        #[cfg(unix)]
        assert_eq!(subfolders(d.path(), true).len(), 3, "a dot folder is hidden on Unix");
    }
}
