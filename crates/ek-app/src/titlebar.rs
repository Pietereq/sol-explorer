//! Own title bar (Arke-style): navigation on the left, search in the middle, window buttons right.
use crate::assets::icon;
use crate::theme::{Elevation, Tokens, tokens};
use crate::workspace::Workspace;
use gpui::{
    AnyElement, Context, Hsla, Window, WindowControlArea, div, prelude::*, px, rgb,
};

pub const HEIGHT: f32 = 40.;

impl Workspace {
    pub fn nav_button(&self, id: &'static str, name: &'static str, enabled: bool, t: &Tokens, cx: &mut Context<Self>, f: fn(&mut Workspace, &mut Context<Workspace>)) -> AnyElement {
        div()
            .id(id)
            .size(px(30.))
            .occlude()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(t.radius)
            .when(enabled, |d| d.cursor_pointer().hover(|s| s.bg(t.hover)))
            .child(icon(name, px(16.), if enabled { t.text } else { t.text_muted.opacity(0.5) }))
            .on_click(cx.listener(move |ws, _, _, cx| {
                if enabled {
                    f(ws, cx);
                    cx.notify();
                }
            }))
            .into_any_element()
    }

    fn window_button(&self, id: &'static str, name: &'static str, area: WindowControlArea, hover: Hsla, t: &Tokens) -> AnyElement {
        let close = matches!(area, WindowControlArea::Close);
        div()
            .id(id)
            .w(px(46.))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            // Occlude the title bar's Drag area behind, else the hit test answers "caption".
            .occlude()
            .window_control_area(area)
            .hover(move |s| s.bg(hover))
            .group(id)
            .child(icon(name, px(15.), t.text).when(close, |i| i.group_hover(id, |s| s.text_color(rgb(0xffffff)))))
            .into_any_element()
    }

    pub fn render_titlebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let h = &self.tabs.active_tab().history;
        let (can_back, can_fwd) = (h.can_back(), h.can_forward());
        let can_up = !self.current_dir().as_os_str().is_empty();
        let folder = crate::platform::display_name(&self.current_dir());
        let filter_empty = self.tabs.active_tab().filter.is_empty();
        let maximized = window.is_maximized();
        div()
            .id("titlebar")
            .h(px(HEIGHT))
            .flex_none()
            .flex()
            .items_center()
            .pl(t.spacing)
            .window_control_area(WindowControlArea::Drag)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(div().mr(t.sp_half()).child(gpui::img("app/eksplorator.png").size(px(20.))))
                    .child(self.nav_button("tb-back", "arrow-left", can_back, &t, cx, |ws, cx| ws.go_history(true, cx)))
                    .child(self.nav_button("tb-fwd", "arrow-right", can_fwd, &t, cx, |ws, cx| ws.go_history(false, cx)))
                    .child(self.nav_button("tb-up", "arrow-up", can_up, &t, cx, |ws, cx| ws.go_up(cx)))
                    .child(self.nav_button("tb-refresh", "rotate-cw", true, &t, cx, |ws, cx| ws.refresh(cx))),
            )
            .child(div().flex_1().h_full())
            .child(
                // Search / filter in the middle.
                div()
                    .id("title-search")
                    .occlude()
                    .w(px(420.))
                    .min_w(px(160.))
                    .h(px(28.))
                    .px(t.spacing)
                    .flex()
                    .items_center()
                    .gap(t.sp_half())
                    .rounded(t.radius)
                    .bg(t.bg_elevated)
                    .border_1()
                    .border_color(if filter_empty { t.highlight } else { t.accent })
                    .when(t.glass, |d| d.shadow(t.glass_shadows(Elevation::Low)))
                    .child(icon("search", px(14.), t.text_muted))
                    .child(div().flex_1().child(self.filter_input.clone()))
                    .when(filter_empty, |d| {
                        d.child(div().text_size(t.font_size * 0.85).text_color(t.text_muted).whitespace_nowrap().child(format!("{folder} · Ctrl+F")))
                    }),
            )
            .child(div().flex_1().h_full())
            .child(
                div()
                    .flex()
                    .h_full()
                    .child(self.window_button("win-min", "minus", WindowControlArea::Min, t.hover, &t))
                    .child(self.window_button("win-max", if maximized { "copy" } else { "square" }, WindowControlArea::Max, t.hover, &t))
                    .child(self.window_button("win-close", "x", WindowControlArea::Close, rgb(0xc42b1c).into(), &t)),
            )
    }
}

