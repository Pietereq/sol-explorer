//! View levels (Ctrl+scroll zoom like Explorer), wrapped views (list, tiles, icon grids with
//! thumbnails) and grouping ("Grupuj według") with collapsible headers.
use crate::a11y::{Accessible, toggled};
use crate::assets;
use crate::icons;
use crate::theme::Tokens;
use crate::workspace::Workspace;
use ek_core::grid::{self, Line};
use ek_core::{
    Entry, GroupBy, Row, SizeState, ViewLevel, format_size, group_rows, kind_label, size_state_text,
};
use gpui::{
    AnyElement, App, Context, DispatchPhase, Entity, ListOffset, ScrollDelta, ScrollEvent,
    ScrollStrategy, SharedString, Window, canvas, div, list, prelude::*, px,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

/// Pixels of wheel/trackpad travel per zoom step (one mouse-wheel notch is ~50 px).
const ZOOM_STEP_PX: f32 = 50.0;
/// Room kept for the scrollbar at the right edge of wrapped views.
const SCROLLBAR_PX: f32 = 10.0;

/// Submenus of the right-click menu on empty space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuSub {
    View,
    Group,
}

/// View-related state of the workspace.
#[derive(Default)]
pub struct ViewState {
    /// Level and grouping last used per folder in this session (Explorer remembers per folder).
    pub memory: HashMap<PathBuf, (ViewLevel, GroupBy)>,
    /// Collapsed group labels per tab.
    pub collapsed: HashMap<u64, HashSet<String>>,
    /// Measured width of the file area (logical px); 0 before the first frame.
    pub width: f32,
    zoom_accum: f32,
    pub menu_sub: Option<MenuSub>,
}

/// Gap between cells of a wrapped view.
fn gap_for(level: ViewLevel) -> f32 {
    match level {
        ViewLevel::List | ViewLevel::SmallIcons => 2.0,
        ViewLevel::Tiles => 4.0,
        ViewLevel::Content => 0.0,
        _ => 6.0,
    }
}

/// First row (grouped) or item position (flat) shown on a line of a wrapped view.
fn first_of_line(lines: &[Line], grouped: bool, line: usize, cols: usize) -> usize {
    if !grouped {
        return line * cols.max(1);
    }
    match lines.get(line) {
        Some(Line::Header(r)) => *r,
        Some(Line::Items(r)) => r.start,
        None => 0,
    }
}

impl Workspace {
    // ---------- public API (also used by the command bar) ----------

    /// Show the active tab at `level`; remembered for the current folder.
    pub fn set_view(&mut self, level: ViewLevel, cx: &mut Context<Self>) {
        let tab = self.tabs.active_tab_mut();
        tab.view = level;
        let (dir, group) = (tab.history.current().to_path_buf(), tab.group);
        self.vs.memory.insert(dir, (level, group));
        self.reveal_selection();
        cx.notify();
    }

    /// Group the active tab's entries; remembered for the current folder.
    pub fn set_group(&mut self, group: GroupBy, cx: &mut Context<Self>) {
        let tab = self.tabs.active_tab_mut();
        if tab.group == group {
            return;
        }
        tab.group = group;
        let (dir, level, id) = (tab.history.current().to_path_buf(), tab.view, tab.id);
        self.vs.memory.insert(dir, (level, group));
        self.regroup(id, cx);
    }

    /// Current level and grouping of the active tab.
    pub fn view_level(&self) -> ViewLevel {
        self.tabs.active_tab().view
    }
    pub fn group_by(&self) -> GroupBy {
        self.tabs.active_tab().group
    }

    /// `steps` levels bigger (positive) or smaller (negative) along the zoom ladder.
    pub fn zoom(&mut self, steps: i32, cx: &mut Context<Self>) {
        let mut v = self.view_level();
        for _ in 0..steps.unsigned_abs() {
            v = if steps > 0 { v.zoom_in() } else { v.zoom_out() };
        }
        if v != self.view_level() {
            self.set_view(v, cx);
        }
    }

    /// Collapse or expand the group `label` of the active tab.
    pub fn toggle_group(&mut self, label: &str, cx: &mut Context<Self>) {
        let id = self.active_id();
        let set = self.vs.collapsed.entry(id).or_default();
        if !set.remove(label) {
            set.insert(label.to_string());
        }
        self.regroup(id, cx);
    }

    // ---------- internals ----------

    /// Ctrl+wheel over the file area.
    fn zoom_scroll(&mut self, delta: &ScrollDelta, cx: &mut Context<Self>) {
        let dy = match delta {
            // A wheel notch is one step, however many lines the system scrolls per notch.
            ScrollDelta::Lines(p) if p.y != 0.0 => {
                self.vs.zoom_accum = 0.0;
                self.zoom(if p.y > 0.0 { 1 } else { -1 }, cx);
                return;
            }
            ScrollDelta::Lines(_) => return,
            ScrollDelta::Pixels(p) => f32::from(p.y),
        };
        // A change of direction starts over.
        if dy.signum() != self.vs.zoom_accum.signum() {
            self.vs.zoom_accum = 0.0;
        }
        self.vs.zoom_accum += dy;
        let steps = (self.vs.zoom_accum / ZOOM_STEP_PX).trunc();
        if steps != 0.0 {
            self.vs.zoom_accum -= steps * ZOOM_STEP_PX;
            self.zoom(steps as i32, cx);
        }
    }

    /// Level and grouping for a folder a tab is opening: remembered, else the defaults.
    pub(crate) fn restore_view(&mut self, tab_id: u64, dir: &Path) {
        let (level, group) = self
            .vs
            .memory
            .get(dir)
            .copied()
            .unwrap_or_else(|| {
                let downloads = crate::platform::home_dir().join("Downloads");
                (self.settings.layout.default_view, ek_core::default_group_for(dir, Some(&downloads), self.settings.layout.default_group))
            });
        if let Some(t) = self.tabs.tabs.iter_mut().find(|t| t.id == tab_id) {
            t.view = level;
            t.group = group;
        }
        self.vs.collapsed.remove(&tab_id);
    }

    /// Rebuild group rows of a tab after its visible entries, grouping or collapsed set changed.
    pub(crate) fn regroup(&mut self, tab_id: u64, cx: &mut Context<Self>) {
        let Some(group) = self.tabs.tabs.iter().find(|t| t.id == tab_id).map(|t| t.group) else { return };
        let collapsed = self.vs.collapsed.get(&tab_id).cloned().unwrap_or_default();
        let Some(view) = self.views.get_mut(&tab_id) else { return };
        view.rev += 1;
        if group == GroupBy::None {
            view.rows = None;
            view.group_task = None;
            cx.notify();
            return;
        }
        let now = SystemTime::now();
        let offset = chrono::Local::now().offset().local_minus_utc();
        if view.visible.len() <= 5000 {
            view.rows = Some(Arc::new(group_rows(&view.combined(), &view.visible, group, now, offset, &collapsed)));
            cx.notify();
            return;
        }
        let (all, visible) = (view.combined(), view.visible.clone());
        view.group_task = Some(cx.spawn(async move |this, cx| {
            let rows = cx.background_spawn(async move { group_rows(&all, &visible, group, now, offset, &collapsed) }).await;
            let _ = this.update(cx, |ws, cx| {
                if let Some(v) = ws.views.get_mut(&tab_id) {
                    v.rows = Some(Arc::new(rows));
                    v.rev += 1;
                }
                cx.notify();
            });
        }));
    }

    /// How many items one Up/Down step moves: the number of columns in wrapped views.
    pub(crate) fn line_step(&self) -> isize {
        match (self.view_level(), self.active_view()) {
            (ViewLevel::Details, _) | (_, None) => 1,
            (_, Some(v)) => v.list_sig.1.max(1) as isize,
        }
    }

    /// Scroll the active view so the entry at visible position `pos` is on screen.
    pub(crate) fn scroll_to_pos(&self, pos: usize) {
        let Some(view) = self.active_view() else { return };
        let row = match &view.rows {
            Some(rows) => rows.iter().position(|r| *r == Row::Item(pos)),
            None => Some(pos),
        };
        let Some(row) = row else { return };
        if self.view_level() == ViewLevel::Details {
            view.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
            return;
        }
        let line = match &view.rows {
            Some(_) => grid::line_of_row(&view.lines, row),
            None => Some(row / view.list_sig.1.max(1)),
        };
        if let Some(l) = line.filter(|&l| l < view.list.item_count()) {
            view.list.scroll_to_reveal_item(l);
        }
    }

    fn reveal_selection(&self) {
        let Some(view) = self.active_view() else { return };
        if let Some(pos) = self.tabs.active_tab().selection.paths().last().and_then(|p| view.position_of(p)) {
            self.scroll_to_pos(pos);
        }
    }

    // ---------- rendering ----------

    /// Invisible layer over the file area: measures its width (wrapped views re-flow on it) and
    /// takes Ctrl+wheel before the list scrolls.
    pub(crate) fn render_zoom_layer(&self, cx: &mut Context<Self>) -> AnyElement {
        let this: Entity<Workspace> = cx.entity();
        let this2 = this.clone();
        canvas(
            move |bounds, window, cx: &mut App| {
                let w = f32::from(bounds.size.width);
                let changed = this.update(cx, |ws, _| {
                    let changed = (ws.vs.width - w).abs() > 0.5;
                    ws.vs.width = w;
                    changed
                });
                // A notify while drawing does not schedule a frame: ask for the next one.
                if changed {
                    let this = this.clone();
                    window.on_next_frame(move |_, cx| this.update(cx, |_, cx| cx.notify()));
                }
                bounds
            },
            move |_, bounds, window, _cx| {
                window.on_mouse_event(move |ev: &ScrollEvent, phase, _window, cx| {
                    if phase == DispatchPhase::Capture && (ev.modifiers.control || ev.modifiers.platform) && bounds.contains(&ev.position) {
                        cx.stop_propagation();
                        this2.update(cx, |ws, cx| ws.zoom_scroll(&ev.delta, cx));
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element()
    }

    /// Group header row: chevron, label, count, thin divider (like Explorer).
    pub(crate) fn render_group_header(&self, ix: usize, label: &str, count: usize, collapsed: bool, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let l = label.to_string();
        let chevron = if collapsed { "chevron-right" } else { "chevron-down" };
        div()
            .id(("group", ix))
            .says(gpui::Role::Button, format!("{label} ({count})"))
            .aria_expanded(!collapsed)
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            // Same height as rows: the details view is a uniform list.
            .h(t.row_height)
            .px(t.sp_half())
            .gap(t.sp_half())
            .rounded(t.radius)
            .cursor_pointer()
            .hover(|s| s.bg(t.hover))
            .child(assets::icon(chevron, t.font_size, t.text_muted))
            .child(div().flex_none().text_size(t.font_size * 1.12).text_color(t.text).child(label.to_string()))
            .child(div().flex_none().text_color(t.text_muted).child(format!("({count})")))
            .child(div().flex_1().h(px(1.)).ml(t.sp_half()).bg(t.border))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |ws, _, _, cx| ws.toggle_group(&l, cx)))
            .into_any_element()
    }

    /// List, tiles and icon grids: lines of cells in a variable-height virtual list.
    pub(crate) fn render_wrapped(&mut self, level: ViewLevel, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let row_h = f32::from(t.row_height);
        let (cw, ch) = level.cell_size(row_h).unwrap_or((240.0, row_h));
        let gap = gap_for(level);
        let pad = f32::from(t.sp_half());
        let width = if self.vs.width > 0.0 { self.vs.width } else { f32::from(window.viewport_size().width) * 0.75 };
        // Content view: one edge-to-edge column.
        let cw = if level.full_width() { (width - 2.0 * pad - SCROLLBAR_PX).max(200.0) } else { cw };
        let cols = grid::columns(width - 2.0 * pad - SCROLLBAR_PX, cw, gap);
        let tab_id = self.active_id();
        let Some(view) = self.views.get_mut(&tab_id) else { return div().flex_1().into_any_element() };
        let sig = (view.rev, cols, level);
        if view.list_sig != sig {
            // Re-flow, keeping the first visible item at the top.
            let grouped_before = !view.lines.is_empty();
            let top = view.list.logical_scroll_top();
            let anchor = first_of_line(&view.lines, grouped_before, top.item_ix, view.list_sig.1);
            let was_scrolled = top.item_ix > 0 && view.list_sig.2 != ViewLevel::Details;
            let (lines, count) = match &view.rows {
                Some(rows) => {
                    let l = grid::pack(rows, cols);
                    let n = l.len();
                    (Arc::new(l), n)
                }
                None => (Arc::new(Vec::new()), grid::flat_line_count(view.visible.len(), cols)),
            };
            view.list.reset_with_uniform_height(count, px(ch + gap));
            if was_scrolled {
                let line = if lines.is_empty() { anchor / cols } else { grid::line_of_row(&lines, anchor).unwrap_or(0) };
                view.list.scroll_to(ListOffset { item_ix: line.min(count.saturating_sub(1)), offset_in_item: px(0.) });
            }
            view.lines = lines;
            view.list_sig = sig;
        }
        let state = view.list.clone();
        let tt = t.clone();
        let scale = window.scale_factor();
        let tab = self.active_id();
        list(state, cx.processor(move |ws, ix: usize, _window, cx| ws.with_tab(tab, |ws| ws.render_line(ix, level, cols, (cw, ch), gap, scale, &tt, cx))))
            .flex_1()
            .w_full()
            .px(t.sp_half())
            .pt(t.sp_half())
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_line(&mut self, ix: usize, level: ViewLevel, cols: usize, cell: (f32, f32), gap: f32, scale: f32, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        enum L {
            Header(String, usize, bool),
            Items(Vec<usize>),
        }
        let Some(view) = self.active_view() else { return div().into_any_element() };
        let content = match &view.rows {
            Some(rows) => match view.lines.get(ix) {
                Some(Line::Header(r)) => match rows.get(*r) {
                    Some(Row::Header { label, count, collapsed }) => L::Header(label.clone(), *count, *collapsed),
                    _ => L::Items(Vec::new()),
                },
                Some(Line::Items(range)) => L::Items(
                    rows.get(range.clone()).unwrap_or(&[]).iter().filter_map(|r| if let Row::Item(p) = r { Some(*p) } else { None }).collect(),
                ),
                None => L::Items(Vec::new()),
            },
            None => L::Items(grid::flat_line_items(ix, view.visible.len(), cols).collect()),
        };
        match content {
            L::Header(label, count, collapsed) => div()
                .w_full()
                .when(ix > 0, |d| d.pt(t.sp_half()))
                .pb(px(2.))
                .child(self.render_group_header(ix, &label, count, collapsed, t, cx))
                .into_any_element(),
            L::Items(ps) => {
                let entries: Vec<(usize, Entry)> = ps.into_iter().filter_map(|p| view.entry(p).cloned().map(|e| (p, e))).collect();
                if level == ViewLevel::Tiles && !view.is_this_pc() {
                    let need: Vec<PathBuf> = entries
                        .iter()
                        .filter(|(_, e)| e.is_dir() && self.sizes.state(&e.path) == SizeState::Pending)
                        .map(|(_, e)| e.path.to_path_buf())
                        .collect();
                    if !need.is_empty() {
                        self.request_sizes(need);
                    }
                }
                div()
                    .flex()
                    .flex_row()
                    .gap(px(gap))
                    .pb(px(gap))
                    .children(entries.iter().map(|(p, e)| self.render_cell(*p, e, level, cell, scale, t, cx)))
                    .into_any_element()
            }
        }
    }

    fn rename_box(&self, t: &Tokens) -> AnyElement {
        div()
            .w_full()
            .px_1()
            .rounded(t.radius / 2.)
            .border_1()
            .border_color(if self.rename_error.is_some() { t.danger } else { t.accent })
            .bg(t.bg_elevated)
            .child(self.rename_input.clone())
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_cell(&mut self, pos: usize, e: &Entry, level: ViewLevel, (cw, ch): (f32, f32), scale: f32, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let selected = self.tabs.active_tab().selection.contains(&e.path);
        let renaming = self.renaming.as_deref() == Some(&*e.path);
        let this_pc = self.active_view().is_some_and(|v| v.is_this_pc());
        let size_state = (e.is_dir() && !this_pc && !ek_core::virt::is_virtual(&e.path)).then(|| self.sizes.state(&e.path));
        let skipped = matches!(size_state, Some(SizeState::Skipped));
        let name: SharedString = e.name.to_string().into();
        let base = div()
            .id(("cell", pos))
            .w(px(cw))
            .h(px(ch))
            .flex_none()
            .rounded(t.radius)
            .overflow_hidden()
            .when(e.hidden || e.system, |d| d.opacity(0.6))
            .when(selected, |d| d.bg(t.selection))
            .when(!selected, |d| d.hover(|s| s.bg(t.hover)))
            .relative()
            .group("item");
        let checkbox = self.settings.layout.item_checkboxes.then(|| self.item_checkbox(e.path.clone(), selected, "item", t, cx));
        let probe = crate::marquee::probe(e.path.clone(), &self.mq.items);
        let cell = match level {
            ViewLevel::List | ViewLevel::SmallIcons | ViewLevel::Details => base
                .flex()
                .flex_row()
                .items_center()
                .gap(t.sp_half())
                .px(t.sp_half())
                .child(self.entry_icon(e, t.row_height * 0.62, t, cx))
                .child(if renaming { self.rename_box(t) } else { div().min_w_0().truncate().child(name).into_any_element() })
                .children(self.entry_dots(e, t)),
            ViewLevel::Content => {
                let size_text = match size_state {
                    Some(s) => size_state_text(s),
                    None if e.is_dir() => String::new(),
                    None => format_size(e.size),
                };
                let date = crate::file_list::modified_text(e).to_string();
                let small = |s: String| div().truncate().text_color(t.text_muted).text_size(t.font_size * 0.9).child(s);
                base.flex()
                    .flex_row()
                    .items_center()
                    .gap(t.spacing)
                    .px(t.spacing)
                    .rounded(px(0.))
                    .border_b_1()
                    .border_color(t.border)
                    .child(self.entry_icon(e, px(36.), t, cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(if renaming { self.rename_box(t) } else { div().truncate().child(name).into_any_element() })
                            .child(small(kind_label(e).to_string())),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_none()
                            .w(px(220.))
                            .when(!date.is_empty(), |d| d.child(small(ek_core::trf!("Data modyfikacji: {date}", "Date modified: {date}"))))
                            .when(!size_text.is_empty(), |d| d.child(small(ek_core::trf!("Rozmiar: {size_text}", "Size: {size_text}")))),
                    )
            }
            ViewLevel::Tiles => {
                let size_text = match size_state {
                    Some(s) => size_state_text(s),
                    None => format_size(e.size),
                };
                base.flex()
                    .flex_row()
                    .items_center()
                    .gap(t.spacing)
                    .px(t.spacing)
                    .child(self.entry_icon(e, px(48.), t, cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(if renaming { self.rename_box(t) } else { div().truncate().child(name).into_any_element() })
                            .child(div().truncate().text_color(t.text_muted).text_size(t.font_size * 0.9).child(kind_label(e)))
                            .when(!size_text.is_empty(), |d| {
                                d.child(div().truncate().text_color(t.text_muted).text_size(t.font_size * 0.9).child(size_text))
                            }),
                    )
            }
            _ => {
                let icon_px = level.grid_icon_px().unwrap_or(64.0);
                let pic = match icons::thumbnail(e, icon_px, scale, cx) {
                    Some(th) => icons::thumbnail_element(&th, icon_px, scale, t),
                    None => self.entry_icon(e, px(icon_px * if e.is_dir() { 0.9 } else { 0.8 }), t, cx),
                };
                base.flex()
                    .flex_col()
                    .items_center()
                    .pt(px(6.))
                    .px(px(6.))
                    .gap(px(4.))
                    .child(div().flex_none().size(px(icon_px)).flex().items_center().justify_center().child(pic))
                    .child(if renaming {
                        self.rename_box(t)
                    } else {
                        div()
                            .w_full()
                            .text_center()
                            .text_size(t.font_size * 0.95)
                            .line_clamp(2)
                            .overflow_hidden()
                            .child(name)
                            .into_any_element()
                    })
            }
        };
        let dots = (!matches!(level, ViewLevel::List | ViewLevel::SmallIcons | ViewLevel::Details)).then(|| self.entry_dots(e, t)).flatten();
        // Like the details list: hidden items and items cut with Ctrl+X look faded.
        let cut = self.cut.contains(&e.path);
        let cell = cell
            .when(cut || e.hidden || e.system, |d| d.opacity(if cut { 0.45 } else { 0.6 }))
            .child(probe)
            .when_some(dots, |d, dots| d.child(div().absolute().top(px(5.)).right(px(6.)).child(dots)))
            .when_some(checkbox, |d, cb| d.child(div().absolute().top(px(4.)).left(px(4.)).child(cb)));
        self.item_handlers(cell, e, skipped, true, t, cx).into_any_element()
    }

    /// "Widok ›" and "Grupuj według ›" items (with their submenus) for the empty-space menu.
    pub(crate) fn render_view_menu_items(&self, flip: bool, t: &Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let open = self.vs.menu_sub;
        let (cur_view, cur_group) = (self.view_level(), self.group_by());
        let entry = |id: &'static str, label: &'static str, which: MenuSub, cx: &mut Context<Self>| {
            let is_open = open == Some(which);
            let sub = is_open.then(|| {
                let items: Vec<AnyElement> = match which {
                    MenuSub::View => ViewLevel::MENU
                        .iter()
                        .map(|&v| {
                            check_item(("mv", v as usize), v.label(), v == cur_view, t)
                                .on_click(cx.listener(move |ws, _, _, cx| {
                                    ws.menu = None;
                                    ws.vs.menu_sub = None;
                                    ws.set_view(v, cx);
                                }))
                                .into_any_element()
                        })
                        .collect(),
                    MenuSub::Group => GroupBy::ALL
                        .iter()
                        .map(|&g| {
                            check_item(("mg", g as usize), g.label(), g == cur_group, t)
                                .on_click(cx.listener(move |ws, _, _, cx| {
                                    ws.menu = None;
                                    ws.vs.menu_sub = None;
                                    ws.set_group(g, cx);
                                }))
                                .into_any_element()
                        })
                        .collect(),
                };
                div()
                    .absolute()
                    .top(px(-4.))
                    .when(!flip, |d| d.left(px(222.)))
                    .when(flip, |d| d.right(px(222.)))
                    .w(px(200.))
                    .p(t.sp_half())
                    .rounded(t.radius)
                    .bg(t.bg_elevated)
                    .border_1()
                    .border_color(t.border)
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .children(items)
            });
            div()
                .id(id)
                .control(gpui::Role::MenuItem, label, t)
                .aria_expanded(is_open)
                .relative()
                .px(t.spacing)
                .h(t.row_height)
                .flex()
                .items_center()
                .rounded(t.radius / 1.5)
                .cursor_pointer()
                .when(is_open, |d| d.bg(t.hover))
                .hover(|s| s.bg(t.hover))
                .child(div().flex_1().child(label))
                .child(assets::icon("chevron-right", t.font_size, t.text_muted))
                .on_hover(cx.listener(move |ws, hovered: &bool, _, cx| {
                    if *hovered && ws.vs.menu_sub != Some(which) {
                        ws.vs.menu_sub = Some(which);
                        cx.notify();
                    }
                }))
                // Hover already opened it; a click must not toggle it shut again.
                .on_click(cx.listener(move |ws, _, _, cx| {
                    ws.vs.menu_sub = Some(which);
                    cx.notify();
                }))
                .children(sub)
                .into_any_element()
        };
        vec![entry("m-view", ek_core::tr("Widok", "View"), MenuSub::View, cx), entry("m-group", ek_core::tr("Grupuj według", "Group by"), MenuSub::Group, cx)]
    }
}

fn check_item(id: (&'static str, usize), label: &'static str, checked: bool, t: &Tokens) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .control(gpui::Role::MenuItemRadio, label, t)
        .aria_toggled(toggled(checked))
        .px(t.sp_half())
        .h(t.row_height)
        .flex()
        .items_center()
        .gap(t.sp_half())
        .rounded(t.radius / 1.5)
        .cursor_pointer()
        .hover(|s| s.bg(t.hover))
        .child(div().w(t.font_size).flex_none().when(checked, |d| d.child(assets::icon("check", t.font_size, t.accent))))
        .child(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_item_of_a_line() {
        assert_eq!(first_of_line(&[], false, 3, 4), 12);
        let lines = vec![Line::Header(0), Line::Items(1..3), Line::Items(3..4)];
        assert_eq!(first_of_line(&lines, true, 1, 2), 1);
        assert_eq!(first_of_line(&lines, true, 2, 2), 3);
        assert_eq!(first_of_line(&lines, true, 9, 2), 0);
    }
}
