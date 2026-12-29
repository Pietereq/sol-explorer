//! Two panes side by side (Ctrl+Shift+D). Each pane shows a tab; clicking a pane makes
//! its tab active, so every action on "the active tab" works in either pane.
//! Shift+F5 / Shift+F6 copy / move the selection into the other pane's folder.
use crate::theme::{Tokens, tokens};
use crate::workspace::{Workspace, elements};
use ek_core::dual::DualPanes;
use ek_core::{Op, OpKind};
use gpui::{AnyElement, Context, Window, div, prelude::*, px};

impl Workspace {
    pub fn toggle_dual(&mut self, cx: &mut Context<Self>) {
        if self.dual.take().is_some() {
            cx.notify();
            return;
        }
        let left = self.active_id();
        // The other pane starts where the next tab is, or in the same folder.
        let right = match self.tabs.tabs.iter().map(|t| t.id).find(|&id| id != left) {
            Some(id) => id,
            None => {
                let p = self.current_dir();
                let id = self.tabs.open(p.clone());
                self.load(id, p, cx);
                id
            }
        };
        self.tabs.activate(left);
        if !self.views.contains_key(&right) {
            let p = self.tabs.tabs.iter().find(|t| t.id == right).map(|t| t.history.current().to_path_buf()).unwrap_or_default();
            self.load(right, p, cx);
        }
        self.dual = Some(DualPanes::new(left, right));
        cx.notify();
    }

    /// Folder of the pane without focus (None when single, or it's not a real folder).
    pub fn other_pane_dir(&self) -> Option<std::path::PathBuf> {
        let d = self.dual?;
        let other = d.other(self.active_id());
        let dir = self.tabs.tabs.iter().find(|t| t.id == other)?.history.current().to_path_buf();
        (!dir.as_os_str().is_empty() && !ek_core::virt::is_virtual(&dir)).then_some(dir)
    }

    pub fn send_to_other_pane(&mut self, mv: bool, cx: &mut Context<Self>) {
        let Some(dest) = self.other_pane_dir() else {
            self.warnings.push(ek_core::tr("Włącz dwa panele (Ctrl+Shift+D) i otwórz folder w drugim panelu.", "Turn on two panes (Ctrl+Shift+D) and open a folder in the other one.").into());
            return;
        };
        if self.current_archive().is_some() {
            // Out of an archive: extract into the other pane's folder.
            self.extract_to(dest, None, cx);
            return;
        }
        let sources = self.selected_paths();
        if sources.is_empty() || sources.iter().any(|s| s.parent() == Some(dest.as_path()) && mv) {
            return;
        }
        let n = sources.len();
        let label = ek_core::trf!("{} {} {} do „{}”", "{} {} {} to “{}”", if mv { ek_core::tr("Przenoszenie", "Moving") } else { ek_core::tr("Kopiowanie", "Copying") }, n, elements(n), crate::platform::display_name(&dest));
        self.submit(Op { kind: if mv { OpKind::Move } else { OpKind::Copy }, sources, dest: Some(dest) }, label, cx);
    }

    /// Keep the pair in step with tab changes; drops it when one of its tabs is gone.
    fn sync_dual(&mut self) -> Option<DualPanes> {
        let mut d = self.dual?;
        let exists = |id: u64| self.tabs.tabs.iter().any(|t| t.id == id);
        if !exists(d.left) || !exists(d.right) || d.left == d.right {
            self.dual = None;
            return None;
        }
        d.on_activate(self.active_id());
        if d.left == d.right {
            self.dual = None;
            return None;
        }
        self.dual = Some(d);
        Some(d)
    }

    /// The list area: one list, or two panes with the focused one outlined.
    pub fn render_lists(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(d) = self.sync_dual() else {
            return self.render_file_list(window, cx).into_any_element();
        };
        let t = tokens(cx).clone();
        let active = self.active_id();
        let other = d.other(active);
        if !self.views.contains_key(&other) {
            let p = self.tabs.tabs.iter().find(|t| t.id == other).map(|t| t.history.current().to_path_buf()).unwrap_or_default();
            self.load(other, p, cx);
        }
        // The pane without focus is drawn as if its tab were active (and drawn first, so
        // the focused pane's item bounds are the ones the rubber band uses).
        let saved = self.tabs.active;
        if let Some(i) = self.tabs.tabs.iter().position(|t| t.id == other) {
            self.tabs.active = i;
        }
        let other_el = self.render_file_list(window, cx).into_any_element();
        let other_dir = self.current_dir();
        self.tabs.active = saved;
        let active_el = self.render_file_list(window, cx).into_any_element();
        let active_dir = self.current_dir();
        let (l, r) = if d.left == active { ((active, active_el, active_dir), (other, other_el, other_dir)) } else { ((other, other_el, other_dir), (active, active_el, active_dir)) };
        div()
            .flex()
            .flex_row()
            .flex_1()
            .min_h_0()
            .gap(px(4.))
            .child(self.pane_box("pane-left", l, active, &t, cx))
            .child(self.pane_box("pane-right", r, active, &t, cx))
            .into_any_element()
    }

    fn pane_box(&self, id: &'static str, (tab, el, dir): (u64, AnyElement, std::path::PathBuf), active: u64, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let focused = tab == active;
        div()
            .id(id)
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .rounded(t.radius)
            .border_1()
            .border_color(if focused { t.accent } else { t.border })
            .overflow_hidden()
            .child(
                div()
                    .flex_none()
                    .px(t.spacing)
                    .h(t.row_height * 0.9)
                    .flex()
                    .items_center()
                    .text_size(t.font_size * 0.9)
                    .text_color(if focused { t.text } else { t.text_muted })
                    .bg(if focused { t.hover } else { t.bg })
                    .child(div().truncate().child(if dir.as_os_str().is_empty() || ek_core::virt::is_virtual(&dir) {
                        crate::platform::display_name(&dir)
                    } else {
                        dir.to_string_lossy().into_owned()
                    })),
            )
            .child(div().flex().flex_col().flex_1().min_h_0().child(el))
            .when(!focused, |d| d.opacity(0.92))
            // Runs before the items' own handlers: they then act on this pane's tab.
            .capture_any_mouse_down(cx.listener(move |ws, _, _, cx| {
                if ws.active_id() != tab {
                    ws.tabs.activate(tab);
                    ws.menu = None;
                    cx.notify();
                }
            }))
            .into_any_element()
    }
}
