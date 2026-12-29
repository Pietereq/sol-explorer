//! The virtualized file list with configurable columns.
use crate::a11y::Accessible;
use crate::theme::{Tokens, tokens};
use crate::workspace::{ContextMenu, Workspace};
use ek_core::settings::ColumnKind;
use ek_core::{Entry, Row, SortKey, SizeState, ViewLevel, format_size, kind_label, size_state_text};
use gpui::{
    AnyElement, ClickEvent, Div, ExternalPaths, MouseMoveEvent, Context, FontWeight, MouseButton, MouseDownEvent, SharedString, Stateful, Window,
    div, prelude::*, px, uniform_list,
};
use std::path::PathBuf;

/// Width of the check-box column in the details view.
const CHECK_W: f32 = 24.0;

pub(crate) fn modified_text(e: &Entry) -> String {
    match e.modified {
        Some(t) => chrono::DateTime::<chrono::Local>::from(t).format(ek_core::date_format()).to_string(),
        None => String::new(),
    }
}

fn kind_text(e: &Entry) -> String {
    kind_label(e)
}

fn sort_key(k: ColumnKind) -> SortKey {
    match k {
        ColumnKind::Name => SortKey::Name,
        ColumnKind::Size => SortKey::Size,
        ColumnKind::Modified => SortKey::Modified,
        ColumnKind::Kind => SortKey::Kind,
    }
}

fn column_title(k: ColumnKind) -> &'static str {
    match k {
        ColumnKind::Name => ek_core::tr("Nazwa", "Name"),
        ColumnKind::Size => ek_core::tr("Rozmiar", "Size"),
        ColumnKind::Modified => ek_core::tr("Data modyfikacji", "Date modified"),
        ColumnKind::Kind => ek_core::tr("Typ", "Type"),
    }
}

impl Workspace {
    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let sort = self.tabs.active_tab().sort;
        let in_results = self.in_results();
        div()
            .flex()
            .flex_row()
            .flex_none()
            .h(t.row_height)
            .px(t.spacing)
            .border_b_1()
            .border_color(t.border)
            .text_color(t.text_muted)
            .text_size(t.font_size * 0.92)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(self.settings.layout.item_checkboxes, |d| {
                d.child(div().w(px(CHECK_W)).flex_none().flex().items_center().justify_center().child(self.select_all_checkbox(&t, cx)))
            })
            .children(self.settings.layout.columns.iter().map(|c| {
                let k = c.kind;
                let active = sort.key == sort_key(k);
                let arrow = if active { if sort.ascending { " ▲" } else { " ▼" } } else { "" };
                let cell = div()
                    .id(SharedString::from(format!("col-{k:?}")))
                    .says(gpui::Role::ColumnHeader, column_title(k))
                    .flex()
                    .items_center()
                    .h_full()
                    .px(t.sp_half())
                    // Column dividers like Explorer's header.
                    .border_r_1()
                    .border_color(t.border)
                    .cursor_pointer()
                    .hover(|s| s.text_color(t.text).bg(t.hover))
                    .when(active, |d| d.text_color(t.text))
                    .when(k == ColumnKind::Size, |d| d.justify_end())
                    .child(format!("{}{arrow}", if k == ColumnKind::Kind && in_results { ek_core::tr("Lokalizacja", "Location") } else { column_title(k) }))
                    .on_click(cx.listener(move |ws, _, _, cx| {
                        let tab = ws.tabs.active_tab_mut();
                        if tab.sort.key == sort_key(k) {
                            tab.sort.ascending = !tab.sort.ascending;
                        } else {
                            tab.sort.key = sort_key(k);
                            tab.sort.ascending = k == ColumnKind::Name;
                        }
                        let id = ws.active_id();
                        ws.recompute(id, cx);
                    }));
                if k == ColumnKind::Name { cell.flex_1().min_w(px(c.width * 0.5)) } else { cell.w(px(c.width)).flex_none() }
            }))
    }

    fn render_row(&mut self, ix: usize, e: &Entry, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let selected = self.tabs.active_tab().selection.contains(&e.path);
        let renaming = self.renaming.as_deref() == Some(&*e.path);
        let path = e.path.clone();
        let entry = e.clone();
        // Hidden / system items and items waiting to be pasted after Ctrl+X look faded.
        let cut = self.cut.contains(&e.path);
        let dim = e.hidden || e.system || cut;
        let size_state = if e.is_dir() && !self.active_view().is_some_and(|v| v.is_this_pc()) && !ek_core::virt::is_virtual(&e.path) {
            Some(self.sizes.state(&e.path))
        } else {
            None
        };
        let checkbox = self.settings.layout.item_checkboxes.then(|| self.item_checkbox(e.path.clone(), selected, "item", t, cx));
        let in_results = self.in_results();
        let mut name_press = Some({
            let p = e.path.clone();
            cx.listener(move |ws, ev: &MouseDownEvent, _, _| ws.drag_origin = Some((ev.position, p.clone())))
        });
        let cells = self.settings.layout.columns.iter().map(|c| {
            let k = c.kind;
            let cell = div().flex().items_center().h_full().px(t.sp_half()).overflow_hidden().whitespace_nowrap();
            let content: AnyElement = match k {
                ColumnKind::Name if renaming => div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .child(
                        div()
                            .px_1()
                            .rounded(t.radius / 2.)
                            .border_1()
                            .border_color(if self.rename_error.is_some() { t.danger } else { t.accent })
                            .bg(t.bg_elevated)
                            .child(self.rename_input.clone()),
                    )
                    .into_any_element(),
                ColumnKind::Name => div()
                    .flex()
                    .items_center()
                    .gap(t.sp_half())
                    .min_w_0()
                    .when_some(name_press.take(), |d, f| d.on_mouse_down(MouseButton::Left, f))
                    .child(self.entry_icon(&entry, t.row_height * 0.62, t, cx))
                    .child(div().truncate().child(entry.name.to_string()))
                    .children(self.entry_dots(&entry, t))
                    .when(entry.denied, |d| d.child(div().text_color(t.text_muted).child("🔒")))
                    .into_any_element(),
                ColumnKind::Size => {
                    let text = match size_state {
                        Some(s) => size_state_text(s),
                        None if entry.is_dir() => format_size(entry.size), // drive used space
                        None => format_size(entry.size),
                    };
                    let muted = matches!(size_state, Some(SizeState::Computing { .. } | SizeState::Skipped));
                    div()
                        .w_full()
                        .flex()
                        .justify_end()
                        .when(muted, |d| d.text_color(t.text_muted))
                        .child(text)
                        .into_any_element()
                }
                ColumnKind::Modified => div().text_color(t.text_muted).child(modified_text(&entry)).into_any_element(),
                ColumnKind::Kind if in_results => div()
                    .text_color(t.text_muted)
                    .truncate()
                    .child(self.result_note(&entry))
                    .into_any_element(),
                ColumnKind::Kind => div().text_color(t.text_muted).truncate().child(kind_text(&entry)).into_any_element(),
            };
            let cell = cell.child(content);
            if k == ColumnKind::Name { cell.flex_1().min_w(px(c.width * 0.5)) } else { cell.w(px(c.width)).flex_none() }
        });
        let skipped = matches!(size_state, Some(SizeState::Skipped));
        let row = div()
            .id(ix)
            .flex()
            .flex_row()
            .w_full()
            .h(t.row_height)
            .px(t.sp_half())
            .rounded(t.radius)
            .when(dim, |d| d.opacity(if cut { 0.45 } else { 0.6 }))
            .when(selected, |d| d.bg(t.selection))
            .when(!selected, |d| d.hover(|s| s.bg(t.hover)))
            .relative()
            .group("item")
            .when_some(checkbox, |d, cb| d.child(div().w(px(CHECK_W)).h_full().flex_none().flex().items_center().justify_center().child(cb)))
            .children(cells)
            .child(crate::marquee::probe(e.path.clone(), &self.mq.items));
        let _ = path;
        // Same element tree whether selected or not: GPUI keeps a pending click
        // under the element's id, and wrapping a freshly selected row (e.g. in an
        // animation) between press and release dropped the second click of a
        // double click on Windows.
        self.item_handlers(row, &entry, skipped, false, t, cx).into_any_element()
    }

    /// Selection, open, drag-out, drop-on-folder and right-click for one entry, in every view.
    /// `drag_anywhere`: a press anywhere on the item may drag it out (grid cells).
    /// Details rows pass false: only the name drags, the rest of the row starts
    /// a rubber-band selection like Windows Explorer.
    pub(crate) fn item_handlers(&self, el: Stateful<Div>, entry: &Entry, skipped: bool, drag_anywhere: bool, t: &Tokens, cx: &mut Context<Self>) -> Stateful<Div> {
        let path = entry.path.clone();
        let open_path = path.clone();
        let drag_path = path.clone();
        let sel = &self.tabs.active_tab().selection;
        let (selected, current) = (sel.contains(&entry.path), sel.paths().last() == Some(&entry.path));
        let el = el
            .says(gpui::Role::ListBoxOption, self.spoken(entry))
            .aria_selected(selected)
            // The keyboard focus stays on the list; this is the item it stands on.
            .when(current, |d| d.aria_active_descendant());
        let drop_target = entry.is_dir().then(|| entry.path.to_path_buf());
        el.when_some(drop_target, |d, target| {
                d.drag_over::<ExternalPaths>({
                    let accent = t.accent;
                    move |s, _, _, _| s.border_1().border_color(accent)
                })
                .on_drop(cx.listener(move |ws, ev: &ExternalPaths, w, cx| {
                    cx.stop_propagation();
                    ws.handle_drop(ev.paths().to_vec(), target.clone(), w, cx)
                }))
            })
            .when(drag_anywhere, |d| {
                d.on_mouse_down(MouseButton::Left, cx.listener(move |ws, ev: &MouseDownEvent, _, _| {
                    ws.drag_origin = Some((ev.position, drag_path.clone()));
                }))
            })
            .on_mouse_move(cx.listener(|ws, ev: &MouseMoveEvent, w, cx| {
                let Some((start, path)) = ws.drag_origin.clone() else { return };
                if ev.pressed_button != Some(MouseButton::Left) {
                    ws.drag_origin = None;
                    return;
                }
                let d = ev.position - start;
                if f32::from(d.x).abs() + f32::from(d.y).abs() < 4.0 {
                    return;
                }
                ws.drag_origin = None;
                if !ws.tabs.active_tab().selection.contains(&path) {
                    ws.click_entry(path, false, false, cx);
                }
                crate::dnd::begin_drag_out(ws.selected_paths(), w, cx);
            }))
            .on_click(cx.listener(move |ws, ev: &ClickEvent, _, cx| {
                let m = ev.modifiers();
                let open = ek_core::Selection::is_open_click(ev.click_count(), ws.mq.first_click.as_deref(), &open_path, m.control, m.shift);
                if ev.click_count() == 1 {
                    ws.mq.first_click = Some(open_path.clone());
                }
                if open {
                    ws.mq.first_click = None;
                    if let Some(e) = ws.active_view().and_then(|v| v.position_of(&open_path).and_then(|i| v.entry(i).cloned())) {
                        ws.open_entry(&e, cx);
                    }
                } else {
                    if skipped && ev.click_count() == 1 {
                        ws.compute_sizes_now(vec![open_path.to_path_buf()]);
                    }
                    ws.click_entry(open_path.clone(), m.control, m.shift, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |ws, ev: &MouseDownEvent, _, cx| {
                    if !ws.tabs.active_tab().selection.contains(&path) {
                        ws.click_entry(path.clone(), false, false, cx);
                    }
                    ws.menu = Some(ContextMenu { position: ev.position, paths: ws.selected_paths() });
                    ws.vs.menu_sub = None;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
    }

    /// An item as read out loud: name, kind, size, date.
    fn spoken(&self, e: &Entry) -> String {
        let mut parts = vec![e.name.to_string(), kind_text(e)];
        if !e.is_dir() {
            parts.push(format_size(e.size));
        } else if let SizeState::Done(n) = self.sizes.state(&e.path) {
            parts.push(format_size(n));
        }
        parts.push(modified_text(e));
        parts.retain(|p| !p.is_empty());
        parts.join(", ")
    }

    pub fn render_file_list(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        // Something else was copied (here or in another program): cut items look normal again.
        if !self.cut.is_empty() {
            self.cut.sync(ek_shell::clipboard_sequence());
        }
        self.mq.items.borrow_mut().clear();
        let Some(view) = self.active_view() else {
            return div().flex_1().into_any_element();
        };
        let count = view.visible.len();
        let scroll = view.scroll.clone();
        let error = view.error.clone();
        let loading = view.loading;
        let empty = count == 0 && !loading;
        let level = self.tabs.active_tab().view;
        let rows = view.rows.clone();
        let body: AnyElement = if let Some(err) = error.filter(|_| count == 0) {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.text_muted)
                .child(ek_core::trf!("Nie można otworzyć folderu: {err}", "Cannot open the folder: {err}"))
                .into_any_element()
        } else if empty {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.text_muted)
                .child(if self.tabs.active_tab().filter.is_empty() { ek_core::tr("Ten folder jest pusty", "This folder is empty") } else { ek_core::tr("Brak wyników", "No results") })
                .into_any_element()
        } else if level != ViewLevel::Details {
            self.render_wrapped(level, &t, window, cx)
        } else {
            let tt = t.clone();
            let lines = rows.as_ref().map_or(count, |r| r.len());
            let tab = self.active_id();
            uniform_list(
                "files",
                lines,
                cx.processor(move |ws, range: std::ops::Range<usize>, _window, cx| ws.with_tab(tab, |ws| {
                    let Some(view) = ws.active_view() else { return Vec::new() };
                    // Grouped: headers between items; `None` marks a header line.
                    let lines: Vec<(usize, Option<(usize, Entry)>)> = match &view.rows {
                        Some(rows) => range
                            .clone()
                            .filter_map(|i| match rows.get(i)? {
                                Row::Header { .. } => Some((i, None)),
                                Row::Item(p) => view.entry(*p).cloned().map(|e| (i, Some((*p, e)))),
                            })
                            .collect(),
                        None => range.clone().filter_map(|i| view.entry(i).cloned().map(|e| (i, Some((i, e))))).collect(),
                    };
                    let rows = view.rows.clone();
                    let entries: Vec<(usize, Entry)> = lines.iter().filter_map(|(_, x)| x.clone()).collect();
                    let this_pc = view.is_this_pc();
                    // Ask for sizes of the folders that are on screen.
                    if !this_pc {
                        let need: Vec<PathBuf> = entries
                            .iter()
                            .filter(|(_, e)| e.is_dir() && ws.sizes.state(&e.path) == SizeState::Pending)
                            .map(|(_, e)| e.path.to_path_buf())
                            .collect();
                        if !need.is_empty() {
                            ws.request_sizes(need);
                        }
                    }
                    lines
                        .iter()
                        .map(|(line, item)| match item {
                            Some((p, e)) => ws.render_row(*p, e, &tt, cx),
                            None => match rows.as_ref().and_then(|r| r.get(*line)) {
                                Some(Row::Header { label, count, collapsed }) => ws.render_group_header(*line, label, *count, *collapsed, &tt, cx),
                                _ => div().h(tt.row_height).into_any_element(),
                            },
                        })
                        .collect()
                })),
            )
            .track_scroll(&scroll)
            .flex_1()
            .w_full()
            .py(t.sp_half())
            .px(t.sp_half())
            .into_any_element()
        };
        div()
            .id("file-list")
            .says(gpui::Role::ListBox, format!("{}, {count} {}", crate::platform::display_name(&self.current_dir()), crate::workspace::elements(count)))
            .key_context(crate::actions::LIST_CONTEXT)
            .track_focus(&self.list_focus)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .drag_over::<ExternalPaths>({
                let hover = t.hover;
                move |s, _, _, _| s.bg(hover)
            })
            .on_drop(cx.listener(|ws, ev: &ExternalPaths, w, cx| {
                let target = ws.current_dir();
                ws.handle_drop(ev.paths().to_vec(), target, w, cx)
            }))
            .on_key_down(cx.listener(|ws, ev, _, cx| {
                if ws.renaming.is_none() && ws.type_to_jump(ev, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|ws, ev: &MouseDownEvent, w, cx| {
                // Items record their press in `drag_origin` before this bubbles up.
                if ws.drag_origin.as_ref().is_some_and(|(p, _)| *p == ev.position) || ws.renaming.is_some() {
                    return;
                }
                ws.list_focus.focus(w, cx);
                ws.menu = None;
                ws.begin_marquee(ev.position, ev.modifiers.control, ev.modifiers.shift, cx);
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(|ws, ev: &MouseDownEvent, _, cx| {
                // Right click on empty space: menu for the folder itself.
                ws.tabs.active_tab_mut().selection.clear();
                ws.menu = Some(ContextMenu { position: ev.position, paths: vec![] });
                ws.vs.menu_sub = None;
                cx.notify();
            }))
            .relative()
            .when(level == ViewLevel::Details, |d| d.child(self.render_header(cx)))
            .child(body)
            .child(self.render_marquee_layer(&t, cx))
            .child(self.render_zoom_layer(cx))
            .when(loading && count == 0, |d| {
                let msg = self.active_view().and_then(|v| v.status.clone()).unwrap_or_else(|| ek_core::tr("Wczytywanie…", "Loading…").into());
                d.child(div().absolute().top(px(60.)).w_full().flex().justify_center().text_color(t.text_muted).child(msg))
            })
            .font_weight(FontWeight::NORMAL)
            .into_any_element()
    }
}
