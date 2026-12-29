//! Toolbar: configurable buttons, breadcrumb path bar (click to type), filter field.
use crate::a11y::Accessible;
use crate::assets::icon;
use crate::theme::{Tokens, tokens};
use crate::workspace::Workspace;
use ek_core::settings::ToolbarButton as B;
use gpui::{AnyElement, Context, SharedString, Window, div, prelude::*, px};
use std::path::{Component, PathBuf};

pub fn glyph(b: B) -> (&'static str, &'static str) {
    match b {
        B::Back => ("←", ek_core::tr("Wstecz", "Back")),
        B::Forward => ("→", ek_core::tr("Dalej", "Forward")),
        B::Up => ("↑", ek_core::tr("Do góry", "Up")),
        B::Refresh => ("⟳", ek_core::tr("Odśwież", "Refresh")),
        B::NewFolder => ("+", ek_core::tr("Nowy folder", "New folder")),
        B::Cut => ("✂", ek_core::tr("Wytnij", "Cut")),
        B::Copy => ("⧉", ek_core::tr("Kopiuj", "Copy")),
        B::Paste => ("📋", ek_core::tr("Wklej", "Paste")),
        B::Rename => ("✎", ek_core::tr("Zmień nazwę", "Rename")),
        B::Delete => ("🗑", ek_core::tr("Usuń", "Delete")),
        B::ToggleHidden => ("◐", ek_core::tr("Pokaż ukryte", "Show hidden")),
        B::Settings => ("⚙", ek_core::tr("Ustawienia", "Settings")),
    }
}

/// Line icon for a toolbar button.
pub fn icon_name(b: B) -> &'static str {
    match b {
        B::Back => "arrow-left",
        B::Forward => "arrow-right",
        B::Up => "arrow-up",
        B::Refresh => "rotate-cw",
        B::NewFolder => "folder-plus",
        B::Cut => "scissors",
        B::Copy => "copy",
        B::Paste => "clipboard-paste",
        B::Rename => "pencil",
        B::Delete => "trash-2",
        B::ToggleHidden => "eye",
        B::Settings => "settings",
    }
}

/// Breadcrumb segments: (label, path). First is always "Ten komputer".
fn crumbs(dir: &std::path::Path) -> Vec<(String, PathBuf)> {
    use ek_core::virt::Virtual;
    match Virtual::parse(dir) {
        None => real_crumbs(dir),
        Some(Virtual::Archive(file, inner)) => {
            let mut out = real_crumbs(file.parent().unwrap_or(std::path::Path::new("")));
            let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            out.push((name, Virtual::Archive(file.clone(), String::new()).to_path()));
            let mut acc = String::new();
            for part in inner.split('/').filter(|p| !p.is_empty()) {
                if !acc.is_empty() {
                    acc.push('/');
                }
                acc.push_str(part);
                out.push((part.to_string(), Virtual::Archive(file.clone(), acc.clone()).to_path()));
            }
            out
        }
        Some(v) => vec![(v.label(), dir.to_path_buf())],
    }
}

fn real_crumbs(dir: &std::path::Path) -> Vec<(String, PathBuf)> {
    let mut out = vec![(ek_core::tr("Ten komputer", "This PC").to_string(), PathBuf::new())];
    let mut acc = PathBuf::new();
    for c in dir.components() {
        acc.push(c.as_os_str());
        match c {
            Component::Prefix(p) => {
                acc.push("\\");
                out.push((p.as_os_str().to_string_lossy().into_owned(), acc.clone()));
            }
            Component::RootDir => {
                if out.len() == 1 {
                    out.push(("/".into(), acc.clone()));
                }
            }
            Component::Normal(n) => out.push((n.to_string_lossy().into_owned(), acc.clone())),
            _ => {}
        }
    }
    out
}

impl Workspace {
    fn tool_button(&self, b: B, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let (_, tip) = glyph(b);
        let ic = if b == B::ToggleHidden && !self.settings.show_hidden { "eye-off" } else { icon_name(b) };
        let enabled = match b {
            B::Back => self.tabs.active_tab().history.can_back(),
            B::Forward => self.tabs.active_tab().history.can_forward(),
            B::Up => !self.current_dir().as_os_str().is_empty(),
            B::Cut | B::Copy | B::Rename | B::Delete => !self.tabs.active_tab().selection.is_empty(),
            _ => true,
        };
        let on = b == B::ToggleHidden && self.settings.show_hidden;
        div()
            .id(SharedString::from(format!("tb-{b:?}")))
            .control(gpui::Role::Button, tip, t)
            .size(px(30.))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(t.radius)
            .when(on, |d| d.bg(t.selection))
            .when(enabled, |d| d.cursor_pointer().hover(|s| s.bg(t.hover)))
            .when(!enabled, |d| d.opacity(0.35))
            .tooltip(move |_, cx| crate::jobs_panel::tooltip(tip, cx))
            .child(icon(ic, px(16.), t.text))
            .on_click(cx.listener(move |ws, _, window, cx| {
                if !enabled {
                    return;
                }
                match b {
                    B::Back => ws.go_history(true, cx),
                    B::Forward => ws.go_history(false, cx),
                    B::Up => ws.go_up(cx),
                    B::Refresh => ws.refresh(cx),
                    B::NewFolder => ws.new_folder(cx),
                    B::Cut => ws.copy(true, cx),
                    B::Copy => ws.copy(false, cx),
                    B::Paste => ws.paste(cx),
                    B::Rename => ws.begin_rename(window, cx),
                    B::Delete => ws.delete(false, cx),
                    B::ToggleHidden => ws.toggle_hidden(cx),
                    B::Settings => ws.toggle_settings(window, cx),
                }
                cx.notify();
            }))
            .into_any_element()
    }

    fn render_path(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let base = div()
            .id("pathbar")
            .flex_1()
            .min_w_0()
            .h(px(30.))
            .px(t.sp_half())
            .flex()
            .items_center()
            .rounded(t.radius)
            .hover(|s| s.bg(t.hover))
            .border_1()
            .border_color(gpui::transparent_black());
        if self.path_editing {
            return base.bg(t.bg_elevated).border_color(t.accent).px(t.spacing).child(self.path_input.clone()).into_any_element();
        }
        let dir = self.current_dir();
        let parts = crumbs(&dir);
        let n = parts.len();
        base.cursor_text()
            .overflow_hidden()
            .children(parts.into_iter().enumerate().map(|(i, (label, path))| {
                let last = i + 1 == n;
                let root_icon = i == 0;
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .child(
                        div()
                            .id(SharedString::from(format!("crumb-{i}")))
                            .control(gpui::Role::Link, label.clone(), t)
                            .px(t.sp_half())
                            .rounded(t.radius / 2.)
                            .cursor_pointer()
                            .when(!last, |d| d.text_color(t.text_muted))
                            .hover(|s| s.bg(t.hover).text_color(t.text))
                            .flex()
                            .items_center()
                            .gap(t.sp_half())
                            .when(root_icon, |d| d.child(icon("monitor", px(14.), t.text_muted)))
                            .when(!root_icon || n == 1, |d| d.child(label))
                            .on_click(cx.listener(move |ws, _, _, cx| {
                                cx.stop_propagation();
                                ws.navigate(path.clone(), cx)
                            })),
                    )
                    .when(!last, |d| d.child(icon("chevron-right", px(12.), t.text_muted)))
            }))
            .on_click(cx.listener(|ws, _, w, cx| ws.begin_path_edit(w, cx)))
            .into_any_element()
    }

    pub fn render_toolbar(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        // With the custom title bar, navigation and search live up there.
        let custom = self.settings.appearance.title_bar == ek_core::settings::TitleBar::Custom;
        let toolbar = self.settings.layout.toolbar.clone();
        let is_nav = |b: &B| matches!(b, B::Back | B::Forward | B::Up | B::Refresh);
        let nav: Vec<AnyElement> = if custom { vec![] } else { toolbar.iter().filter(|b| is_nav(b)).map(|&b| self.tool_button(b, &t, cx)).collect() };
        let command_bar = self.settings.layout.toolbar_style == ek_core::settings::ToolbarStyle::CommandBar;
        let rest: Vec<AnyElement> = if command_bar { vec![] } else { toolbar.iter().filter(|b| !is_nav(b)).map(|&b| self.tool_button(b, &t, cx)).collect() };
        let path_row = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .px(t.spacing)
            .py(t.sp_half() * 1.5)
            .border_b_1()
            .border_color(t.border)
            .children(nav)
            .child(self.render_path(&t, cx))
            .when(!custom, |d| {
                d.child(
                    div()
                        .w(px(200.))
                        .flex_none()
                        .h(px(30.))
                        .px(t.spacing)
                        .ml(t.sp_half())
                        .flex()
                        .items_center()
                        .gap(t.sp_half())
                        .rounded(t.radius)
                        .bg(t.bg_elevated)
                        .border_1()
                        .border_color(t.border)
                        .child(icon("search", px(14.), t.text_muted))
                        .child(self.filter_input.clone()),
                )
            })
            .child(div().w(t.sp_half()))
            .children(rest)
            // Sort and view menus, as in Explorer's command bar.
            .when(!command_bar, |d| {
                let view_ic = crate::commandbar::view_icon(self.tabs.active_tab().view);
                d.child(div().w(px(1.)).h(px(20.)).mx(t.sp_half()).bg(t.border))
                    .child(
                        self.cmd_button("tb-sort", "arrow-up-down", None, true, true, &t)
                            .on_click(cx.listener(|ws, ev, _, cx| ws.open_dropdown(crate::commandbar::DropdownKind::Sort, ev, cx))),
                    )
                    .child(
                        self.cmd_button("tb-view", view_ic, None, true, true, &t)
                            .on_click(cx.listener(|ws, ev, _, cx| ws.open_dropdown(crate::commandbar::DropdownKind::View, ev, cx))),
                    )
                    .child(
                        self.cmd_button("tb-more", "ellipsis", None, true, false, &t)
                            .on_click(cx.listener(|ws, ev, _, cx| ws.open_dropdown(crate::commandbar::DropdownKind::More, ev, cx))),
                    )
            });
        if command_bar {
            div().flex().flex_col().flex_none().child(path_row.border_b_0()).child(self.render_command_bar(cx)).into_any_element()
        } else {
            path_row.into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::crumbs;
    use std::path::Path;

    #[test]
    fn crumbs_start_with_this_pc() {
        let c = crumbs(Path::new(""));
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].0, "Ten komputer");
    }

    #[cfg(unix)]
    #[test]
    fn crumbs_unix_path() {
        let c = crumbs(Path::new("/home/user"));
        let labels: Vec<&str> = c.iter().map(|x| x.0.as_str()).collect();
        assert_eq!(labels, ["Ten komputer", "/", "home", "user"]);
        assert_eq!(c[3].1, Path::new("/home/user"));
    }

    #[cfg(windows)]
    #[test]
    fn crumbs_windows_path() {
        let c = crumbs(Path::new(r"C:\Users\Pedro"));
        let labels: Vec<&str> = c.iter().map(|x| x.0.as_str()).collect();
        assert_eq!(labels, ["Ten komputer", "C:", "Users", "Pedro"]);
        assert_eq!(c[1].1, Path::new(r"C:\"));
    }

    #[test]
    fn crumbs_of_result_lists_and_archives() {
        use ek_core::labels::TagColor;
        use ek_core::virt::Virtual;
        let c = crumbs(&Virtual::Tag(TagColor::Red).to_path());
        let labels: Vec<&str> = c.iter().map(|x| x.0.as_str()).collect();
        assert_eq!(labels, ["Tag: Czerwony"]);

        let base = std::env::temp_dir();
        let zip = base.join("pack.zip");
        let c = crumbs(&Virtual::Archive(zip.clone(), "docs/img".into()).to_path());
        let tail: Vec<&str> = c.iter().rev().take(3).map(|x| x.0.as_str()).collect();
        assert_eq!(tail, ["img", "docs", "pack.zip"]);
        assert_eq!(c[c.len() - 2].1, Virtual::Archive(zip.clone(), "docs".into()).to_path());
        assert_eq!(c[c.len() - 3].1, Virtual::Archive(zip, String::new()).to_path());
        assert_eq!(c[c.len() - 4].1, base, "the folder holding the archive comes before it");
    }
}
