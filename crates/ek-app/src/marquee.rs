//! Rubber-band selection over empty space, and per-item check boxes.
//!
//! Every rendered item carries a tiny probe that records its window bounds
//! while the frame is laid out; the drag tests its rectangle against those.

use crate::a11y::{Accessible, toggled};
use crate::assets::icon;
use crate::theme::Tokens;
use crate::workspace::Workspace;
use ek_core::marquee::{Marquee, Rect};
use gpui::{
    AnyElement, Bounds, ClickEvent, Context, DispatchPhase, MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Point, Task, canvas,
    div, point, prelude::*, px, quad,
};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Item bounds recorded during the last frame (window coordinates).
pub type ItemBounds = Rc<RefCell<Vec<(Arc<Path>, Bounds<Pixels>)>>>;

/// Pixels from the list edge where dragging starts to auto-scroll.
const EDGE: f32 = 28.0;

#[derive(Default)]
pub struct MarqueeState {
    pub drag: Option<Active>,
    pub items: ItemBounds,
    /// The list viewport in window coordinates (from the last frame).
    pub viewport: Rc<RefCell<Option<Bounds<Pixels>>>>,
    /// Item the last single click landed on (a double click must hit the same one).
    pub first_click: Option<Arc<Path>>,
}

pub struct Active {
    drag: Marquee,
    cursor: Point<Pixels>,
    tab: u64,
    _tick: Task<()>,
}

fn rect_of(b: &Bounds<Pixels>) -> Rect {
    Rect::from_origin_size(f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height))
}

/// Records `path`'s on-screen bounds each frame. Put it inside a `relative()` item.
pub fn probe(path: Arc<Path>, items: &ItemBounds) -> impl IntoElement {
    let items = items.clone();
    canvas(move |bounds, _, _| items.borrow_mut().push((path, bounds)), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
}

impl Workspace {
    /// Pixels the active list is scrolled down from its top.
    pub(crate) fn list_scroll_y(&self) -> f32 {
        let Some(v) = self.active_view() else { return 0.0 };
        if self.tabs.active_tab().view == ek_core::ViewLevel::Details {
            -f32::from(v.scroll.0.borrow().base_handle.offset().y)
        } else {
            -f32::from(v.list.scroll_px_offset_for_scrollbar().y)
        }
    }

    fn scroll_list_by(&self, dy: f32) {
        let Some(v) = self.active_view() else { return };
        if self.tabs.active_tab().view == ek_core::ViewLevel::Details {
            let h = v.scroll.0.borrow().base_handle.clone();
            let o = h.offset();
            let max = f32::from(h.max_offset().y);
            let y = (f32::from(o.y) - dy).clamp(-max, 0.0);
            h.set_offset(point(o.x, px(y)));
        } else {
            v.list.scroll_by(px(dy));
        }
    }

    /// Left press on empty list space.
    pub(crate) fn begin_marquee(&mut self, pos: Point<Pixels>, ctrl: bool, shift: bool, cx: &mut Context<Self>) {
        // Nothing changes on press: re-rendering the row under the pointer between
        // press and release would swallow the row's click (and double clicks).
        let keep = ctrl || shift;
        let base = if keep { self.tabs.active_tab().selection.paths() } else { Vec::new() };
        let mut drag = Marquee::new((f32::from(pos.x), f32::from(pos.y)), self.list_scroll_y(), base, ctrl);
        drag.set_on_item(self.mq.items.borrow().iter().any(|(_, b)| b.contains(&pos)));
        // Ticks keep auto-scroll going and re-test items after the list scrolls.
        let tick = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(16)).await;
                let alive = this.update(cx, |ws, cx| ws.marquee_tick(cx)).unwrap_or(false);
                if !alive {
                    break;
                }
            }
        });
        self.mq.drag = Some(Active { drag, cursor: pos, tab: self.active_id(), _tick: tick });
        cx.notify();
    }

    pub(crate) fn marquee_move(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some(a) = self.mq.drag.as_mut() {
            a.cursor = pos;
        }
        self.marquee_refresh(cx);
    }

    fn marquee_tick(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(a) = self.mq.drag.as_ref() else { return false };
        if a.tab != self.active_id() {
            self.mq.drag = None;
            cx.notify();
            return false;
        }
        if a.drag.started() {
            if let Some(vp) = *self.mq.viewport.borrow() {
                let y = f32::from(a.cursor.y);
                let (top, bottom) = (f32::from(vp.origin.y), f32::from(vp.origin.y + vp.size.height));
                let dy = if y < top + EDGE {
                    -(top + EDGE - y).min(120.0) / 4.0
                } else if y > bottom - EDGE {
                    (y - (bottom - EDGE)).min(120.0) / 4.0
                } else {
                    0.0
                };
                if dy != 0.0 {
                    self.scroll_list_by(dy);
                    cx.notify();
                }
            }
        }
        self.marquee_refresh(cx);
        true
    }

    fn marquee_refresh(&mut self, cx: &mut Context<Self>) {
        let scroll = self.list_scroll_y();
        let Some(a) = self.mq.drag.as_mut() else { return };
        let cursor = (f32::from(a.cursor.x), f32::from(a.cursor.y));
        let was = a.drag.started();
        if !a.drag.track(cursor, scroll) {
            return;
        }
        let rect = a.drag.rect(cursor, scroll);
        let vp = self.mq.viewport.borrow().as_ref().map(rect_of);
        let items = self.mq.items.borrow();
        let on_screen = items.iter().map(|(p, b)| (p, rect_of(b))).filter(|(_, r)| vp.as_ref().is_none_or(|v| v.intersects(r)));
        let changed = a.drag.update(&rect, on_screen);
        drop(items);
        if changed || !was {
            let sel = a.drag.selection();
            self.tabs.active_tab_mut().selection.set_paths(sel);
        }
        if changed || !was || a.drag.started() {
            cx.notify();
        }
    }

    pub(crate) fn end_marquee(&mut self, cx: &mut Context<Self>) {
        if let Some(a) = self.mq.drag.take() {
            if a.drag.release_clears() {
                self.tabs.active_tab_mut().selection.clear();
            }
            cx.notify();
        }
    }

    /// Absolute layer over the list: tracks the viewport, draws the rectangle and
    /// follows the mouse anywhere in the window while a drag is on.
    pub(crate) fn render_marquee_layer(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let viewport = self.mq.viewport.clone();
        let active = self.mq.drag.as_ref().map(|a| (a.drag.started(), a.drag.rect((f32::from(a.cursor.x), f32::from(a.cursor.y)), self.list_scroll_y())));
        let weak = cx.entity().downgrade();
        let (fill, border) = (t.accent.opacity(0.16), t.accent.opacity(0.8));
        // The details view's column header is not part of the scrolling area.
        let inset = if self.tabs.active_tab().view == ek_core::ViewLevel::Details { t.row_height } else { px(0.) };
        canvas(
            move |mut bounds, _, _| {
                bounds.origin.y += inset;
                bounds.size.height = (bounds.size.height - inset).max(px(0.));
                *viewport.borrow_mut() = Some(bounds);
                bounds
            },
            move |_, bounds, window, _| {
                let Some((started, r)) = active else { return };
                let w1 = weak.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    let _ = w1.update(cx, |ws, cx| {
                        if ev.pressed_button == Some(MouseButton::Left) {
                            ws.marquee_move(ev.position, cx);
                        } else {
                            ws.end_marquee(cx);
                        }
                    });
                });
                let w2 = weak.clone();
                window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble && ev.button == MouseButton::Left {
                        let _ = w2.update(cx, |ws, cx| ws.end_marquee(cx));
                    }
                });
                if !started {
                    return;
                }
                // Clip to the list.
                let x0 = r.x0.max(f32::from(bounds.origin.x));
                let y0 = r.y0.max(f32::from(bounds.origin.y));
                let x1 = r.x1.min(f32::from(bounds.origin.x + bounds.size.width));
                let y1 = r.y1.min(f32::from(bounds.origin.y + bounds.size.height));
                if x1 <= x0 || y1 <= y0 {
                    return;
                }
                let b = Bounds::from_corners(point(px(x0), px(y0)), point(px(x1), px(y1)));
                window.paint_quad(quad(b, px(2.), fill, px(1.), border, Default::default()));
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element()
    }

    /// Check box for one item: shown on hover (via the item's `group`) or when checked.
    pub(crate) fn item_checkbox(&self, path: Arc<Path>, checked: bool, group: &'static str, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        checkbox_box(checked, t)
            .id(gpui::ElementId::Name(format!("cb-{}", path.display()).into()))
            .when(!checked, |d| d.opacity(0.).group_hover(group, |s| s.opacity(1.)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |ws, _: &ClickEvent, w, cx| {
                cx.stop_propagation();
                ws.list_focus.focus(w, cx);
                ws.tabs.active_tab_mut().selection.toggle(path.clone());
                cx.notify();
            }))
            .into_any_element()
    }

    /// Header check box: selects every visible item, or clears when all are.
    pub(crate) fn select_all_checkbox(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let n = self.active_view().map_or(0, |v| v.visible.len());
        let all = self.tabs.active_tab().selection.all_selected(n);
        checkbox_box(all, t)
            .id("cb-all")
            .control(gpui::Role::CheckBox, ek_core::tr("Zaznacz wszystko", "Select all"), t)
            .aria_toggled(toggled(all))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |ws, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                if all {
                    ws.tabs.active_tab_mut().selection.clear();
                } else if let Some(v) = ws.active_view() {
                    let entries = v.visible_entries();
                    ws.tabs.active_tab_mut().selection.select_all(&entries);
                }
                cx.notify();
            }))
            .into_any_element()
    }
}

fn checkbox_box(checked: bool, t: &Tokens) -> gpui::Div {
    div()
        .flex_none()
        .size(px(16.))
        .rounded(px(4.))
        .border_1()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(checked, |d| d.bg(t.accent).border_color(t.accent).child(icon("check", px(12.), t.accent_text)))
        .when(!checked, |d| d.bg(t.bg_elevated).border_color(t.text_muted))
}
