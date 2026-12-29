//! The window: sidebar, toolbar, list and everything on top.
use super::*;

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.remember_session(cx);
        self.focus_password(window, cx);
        let dialog = self.dialog_open();
        if std::mem::replace(&mut self.had_dialog, dialog) && !dialog && !self.settings_open() {
            self.list_focus.focus(window, cx);
        }
        let t = tokens(cx).clone();
        let layout = self.settings.layout.clone();
        let a = self.settings.appearance.clone();
        // Backdrop can change live (Mica/blur); title bar style needs a restart.
        if self.applied_backdrop != Some(a.backdrop) {
            window.set_background_appearance(crate::theme::backdrop(a.backdrop));
            self.applied_backdrop = Some(a.backdrop);
        }
        let card = a.content_style == ek_core::settings::ContentStyle::Card;
        let custom_title = a.title_bar == ek_core::settings::TitleBar::Custom;
        let sidebar = if layout.sidebar_visible { Some(self.render_sidebar(window, cx).into_any_element()) } else { None };
        let main = div().flex().flex_col().flex_1().min_w_0().h_full();
        let main = match self.settings_page.clone() {
            Some(page) => main.child(page),
            None => {
                // Folder or tab change: the list fades in (one opacity on the container, never per row).
                let list_key = crate::anim::key((self.active_id(), self.current_dir()));
                let dual = self.dual.is_some();
                let list = div().flex().flex_col().flex_1().min_w_0().h_full().child(self.render_lists(window, cx));
                // Two panes: no fade when focus moves between them.
                let list_key = if dual { crate::anim::key(0u8) } else { list_key };
                let pane = self.render_side_pane(&t, window, cx);
                main.child(self.render_toolbar(window, cx)).child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_1()
                        .min_h_0()
                        .child(crate::anim::enter(
                            list,
                            crate::anim::id("list-fade", list_key),
                            &t,
                            crate::anim::CONTENT,
                            |d, v| d.opacity(crate::anim::fade(v, 0.35)),
                        ))
                        .children(pane),
                )
                    .children(self.render_pick_bar(cx))
                    .children(self.render_update_bar(cx))
                    .when(layout.status_bar, |d| d.child(self.render_status(cx)))
            }
        };
        // Card style: the list sits on a raised rounded surface over the window chrome.
        let main = if card {
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .pb(t.spacing)
                .when(layout.sidebar_visible && layout.sidebar_side == ek_core::settings::Side::Left, |d| d.pr(t.spacing))
                .when(layout.sidebar_visible && layout.sidebar_side == ek_core::settings::Side::Right, |d| d.pl(t.spacing))
                .when(!layout.sidebar_visible, |d| d.px(t.spacing))
                .when(!custom_title, |d| d.pt(t.spacing))
                .child(
                    main.rounded(t.radius * 1.6)
                        .bg(t.bg)
                        .border_1()
                        .raised(&t, crate::theme::Elevation::Low)
                        .overflow_hidden(),
                )
                .into_any_element()
        } else {
            main.bg(t.bg).into_any_element()
        };
        let mut row = div().flex().flex_row().flex_1().min_h_0().w_full();
        row = match (sidebar, layout.sidebar_side) {
            (Some(s), ek_core::settings::Side::Left) => row.child(s).child(main),
            (Some(s), ek_core::settings::Side::Right) => row.child(main).child(s),
            (None, _) => row.child(main),
        };
        let body = div()
            .flex()
            .flex_col()
            .size_full()
            .when(custom_title, |d| d.child(self.render_titlebar(window, cx)))
            .child(row);
        let root = div()
            .id("workspace")
            .role(gpui::Role::Application)
            .aria_label(ek_core::DISPLAY_NAME)
            .key_context(CONTEXT)
            .on_action(cx.listener(|ws, _: &FocusNext, w, cx| ws.move_focus(true, w, cx)))
            .on_action(cx.listener(|ws, _: &FocusPrev, w, cx| ws.move_focus(false, w, cx)))
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .bg(if card { t.sidebar } else { t.bg })
            .text_color(t.text)
            .font_family(t.font_family.clone())
            .when_some(t.font_weight, |d, w| d.font_weight(w))
            .text_size(t.font_size)
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|ws, _, _, cx| {
                if ws.menu.take().is_some() | ws.dropdown.take().is_some() {
                    cx.notify();
                }
            }))
            .child(match t.tint {
                // Tint is laid over the base color, under the content.
                Some(tint) => div().size_full().bg(tint).child(body).into_any_element(),
                None => body.into_any_element(),
            })
            .children(self.render_jobs(cx))
            .children(self.render_warnings(cx))
            .children(self.render_confirm(cx))
            .children(self.render_conflict(cx))
            .children(self.render_report(cx))
            .children(self.render_batch_rename(cx))
            .children(self.render_disk_map(window, cx))
            .children(self.render_tidy(cx))
            .children(self.render_password(cx))
            .children(self.render_search(cx))
            .children(self.render_quick_look(window, cx))
            .children(self.render_menu(window, cx))
            .children(self.render_dropdown(cx));
        if self.settings_open() {
            // File actions must not act on the hidden list; ctrl-, closes the page, except
            // while a shortcut is being recorded (then the keystroke goes to the recorder).
            return root.on_action(cx.listener(|ws, _: &OpenSettings, w, cx| {
                if ws.settings_capturing(cx) {
                    cx.propagate();
                } else {
                    ws.close_settings(w, cx);
                }
            }));
        }
        self.register_actions(root, cx)
    }
}
