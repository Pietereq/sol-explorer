//! Toolbar: configurable buttons, breadcrumb path bar (click to type), filter field.
use crate::theme::{Tokens, tokens};
use crate::workspace::Workspace;
use ek_core::settings::ToolbarButton as B;
use gpui::{AnyElement, Context, SharedString, Window, div, prelude::*, px};
use std::path::{Component, PathBuf};

pub fn glyph(b: B) -> (&'static str, &'static str) {
    match b {
        B::Back => ("←", "Wstecz"),
        B::Forward => ("→", "Dalej"),
        B::Up => ("↑", "Do góry"),
        B::Refresh => ("⟳", "Odśwież"),
        B::NewFolder => ("+", "Nowy folder"),
        B::Cut => ("✂", "Wytnij"),
        B::Copy => ("⧉", "Kopiuj"),
        B::Paste => ("📋", "Wklej"),
        B::Rename => ("✎", "Zmień nazwę"),
        B::Delete => ("🗑", "Usuń"),
        B::ToggleHidden => ("◐", "Pokaż ukryte"),
        B::Settings => ("⚙", "Ustawienia"),
    }
}

/// Breadcrumb segments: (label, path). First is always "Ten komputer".
fn crumbs(dir: &std::path::Path) -> Vec<(String, PathBuf)> {
    let mut out = vec![("Ten komputer".to_string(), PathBuf::new())];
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
        let (g, tip) = glyph(b);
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
            .size(t.row_height * 1.1)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(t.radius)
            .when(on, |d| d.bg(t.selection))
            .when(enabled, |d| d.cursor_pointer().hover(|s| s.bg(t.hover)))
            .when(!enabled, |d| d.opacity(0.35))
            .tooltip(move |_, cx| crate::jobs_panel::tooltip(tip, cx))
            .child(g)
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
                    B::Cut => ws.copy(true),
                    B::Copy => ws.copy(false),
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
            .h(t.row_height * 1.1)
            .px(t.spacing)
            .flex()
            .items_center()
            .rounded(t.radius)
            .bg(t.bg_elevated)
            .border_1()
            .border_color(t.border);
        if self.path_editing {
            return base.border_color(t.accent).child(self.path_input.clone()).into_any_element();
        }
        let dir = self.current_dir();
        let parts = crumbs(&dir);
        let n = parts.len();
        base.cursor_text()
            .overflow_hidden()
            .children(parts.into_iter().enumerate().map(|(i, (label, path))| {
                let last = i + 1 == n;
                let label = if i == 0 && n > 1 { "🖥".to_string() } else { label };
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .child(
                        div()
                            .id(SharedString::from(format!("crumb-{i}")))
                            .px(t.sp_half())
                            .rounded(t.radius / 2.)
                            .cursor_pointer()
                            .when(!last, |d| d.text_color(t.text_muted))
                            .hover(|s| s.bg(t.hover).text_color(t.text))
                            .child(label)
                            .on_click(cx.listener(move |ws, _, _, cx| {
                                cx.stop_propagation();
                                ws.navigate(path.clone(), cx)
                            })),
                    )
                    .when(!last, |d| d.child(div().text_color(t.text_muted).child("›")))
            }))
            .on_click(cx.listener(|ws, _, w, cx| ws.begin_path_edit(w, cx)))
            .into_any_element()
    }

    pub fn render_toolbar(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let buttons: Vec<AnyElement> = self.settings.layout.toolbar.clone().into_iter().map(|b| self.tool_button(b, &t, cx)).collect();
        let (nav, rest): (Vec<_>, Vec<_>) = buttons.into_iter().enumerate().partition(|(i, _)| {
            matches!(self.settings.layout.toolbar.get(*i), Some(B::Back | B::Forward | B::Up | B::Refresh))
        });
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(t.sp_half())
            .px(t.spacing)
            .py(t.sp_half() * 1.5)
            .border_b_1()
            .border_color(t.border)
            .children(nav.into_iter().map(|(_, e)| e))
            .child(self.render_path(&t, cx))
            .child(
                div()
                    .w(px(200.))
                    .flex_none()
                    .h(t.row_height * 1.1)
                    .px(t.spacing)
                    .flex()
                    .items_center()
                    .rounded(t.radius)
                    .bg(t.bg_elevated)
                    .border_1()
                    .border_color(t.border)
                    .child(self.filter_input.clone()),
            )
            .children(rest.into_iter().map(|(_, e)| e))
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
}
