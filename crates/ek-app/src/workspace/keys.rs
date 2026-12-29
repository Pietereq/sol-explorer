//! What every keyboard and mouse command does.
use super::*;

impl Workspace {
    // ---------- action handlers ----------

    pub(super) fn register_actions<E: InteractiveElement>(&self, el: E, cx: &mut Context<Self>) -> E {
        el.on_action(cx.listener(|ws, _: &Copy, _, cx| ws.copy(false, cx)))
            .on_action(cx.listener(|ws, _: &Cut, _, cx| ws.copy(true, cx)))
            .on_action(cx.listener(|ws, _: &Paste, _, cx| ws.paste(cx)))
            .on_action(cx.listener(|ws, _: &Delete, _, cx| ws.delete(false, cx)))
            .on_action(cx.listener(|ws, _: &DeletePermanent, _, cx| ws.delete(true, cx)))
            .on_action(cx.listener(|ws, _: &Rename, w, cx| ws.begin_rename(w, cx)))
            .on_action(cx.listener(|ws, _: &NewFolder, _, cx| ws.new_folder(cx)))
            .on_action(cx.listener(|ws, _: &NewTab, _, cx| {
                let p = ws.current_dir();
                ws.open_tab(p, cx)
            }))
            .on_action(cx.listener(|ws, _: &CloseTab, _, cx| {
                let id = ws.active_id();
                ws.close_tab(id, cx)
            }))
            .on_action(cx.listener(|ws, _: &ReopenTab, _, cx| ws.reopen_tab(cx)))
            .on_action(cx.listener(|ws, _: &ToggleDualPane, _, cx| ws.toggle_dual(cx)))
            .on_action(cx.listener(|ws, _: &GlobalSearch, w, cx| ws.open_search(w, cx)))
            .on_action(cx.listener(|ws, _: &Undo, w, cx| ws.undo_or_redo(false, w, cx)))
            .on_action(cx.listener(|ws, _: &Redo, w, cx| ws.undo_or_redo(true, w, cx)))
            .on_action(cx.listener(|ws, _: &CopyPath, _, cx| ws.copy_paths(cx)))
            .on_action(cx.listener(|ws, _: &OpenTerminal, _, cx| ws.open_terminal_here(cx)))
            .on_action(cx.listener(|ws, _: &DiskMap, _, cx| {
                let d = ws.current_dir();
                ws.open_disk_map(d, cx)
            }))
            .on_action(cx.listener(|ws, _: &CopyToOther, _, cx| ws.send_to_other_pane(false, cx)))
            .on_action(cx.listener(|ws, _: &MoveToOther, _, cx| ws.send_to_other_pane(true, cx)))
            .on_action(cx.listener(|ws, _: &DuplicateTab, _, cx| {
                let id = ws.active_id();
                ws.duplicate_tab(id, cx)
            }))
            .on_action(cx.listener(|ws, _: &NextTab, _, cx| {
                ws.tabs.next();
                let id = ws.active_id();
                ws.activate_tab(id, cx)
            }))
            .on_action(cx.listener(|ws, _: &PrevTab, _, cx| {
                ws.tabs.prev();
                let id = ws.active_id();
                ws.activate_tab(id, cx)
            }))
            .on_action(cx.listener(|ws, _: &Back, _, cx| ws.go_history(true, cx)))
            // Mouse side buttons (XButton1 / XButton2): back and forward, anywhere in the window.
            .on_mouse_down(MouseButton::Navigate(NavigationDirection::Back), cx.listener(|ws, _, _, cx| {
                if let Some(back) = mouse_history(MouseButton::Navigate(NavigationDirection::Back)) {
                    ws.go_history(back, cx);
                }
            }))
            .on_mouse_down(MouseButton::Navigate(NavigationDirection::Forward), cx.listener(|ws, _, _, cx| {
                if let Some(back) = mouse_history(MouseButton::Navigate(NavigationDirection::Forward)) {
                    ws.go_history(back, cx);
                }
            }))
            .on_action(cx.listener(|ws, _: &Forward, _, cx| ws.go_history(false, cx)))
            .on_action(cx.listener(|ws, _: &Up, _, cx| ws.go_up(cx)))
            .on_action(cx.listener(|ws, _: &Refresh, _, cx| ws.refresh(cx)))
            .on_action(cx.listener(|ws, _: &FocusPath, w, cx| ws.begin_path_edit(w, cx)))
            .on_action(cx.listener(|ws, _: &FocusFilter, w, cx| {
                ws.filter_input.read(cx).focus_handle(cx).focus(w, cx);
                cx.notify()
            }))
            .on_action(cx.listener(|ws, _: &SelectAll, _, cx| {
                let entries = ws.active_view().map(|v| v.visible_entries()).unwrap_or_default();
                ws.tabs.active_tab_mut().selection.select_all(&entries);
                cx.notify()
            }))
            .on_action(cx.listener(|ws, _: &ToggleHidden, _, cx| ws.toggle_hidden(cx)))
            .on_action(cx.listener(|ws, _: &OpenSettings, w, cx| ws.toggle_settings(w, cx)))
            .on_action(cx.listener(|ws, _: &ComputeSizes, _, cx| {
                let mut paths = ws.selected_paths();
                if paths.is_empty() {
                    paths = ws.active_view().map(|v| v.visible_entries().into_iter().filter(|e| e.is_dir()).map(|e| e.path.to_path_buf()).collect()).unwrap_or_default();
                }
                ws.compute_sizes_now(paths);
                cx.notify()
            }))
            .on_action(cx.listener(|ws, _: &MoveUp, _, cx| ws.move_cursor(-ws.line_step(), false, cx)))
            .on_action(cx.listener(|ws, _: &MoveDown, _, cx| ws.move_cursor(ws.line_step(), false, cx)))
            .on_action(cx.listener(|ws, _: &ExtendUp, _, cx| ws.move_cursor(-ws.line_step(), true, cx)))
            .on_action(cx.listener(|ws, _: &ExtendDown, _, cx| ws.move_cursor(ws.line_step(), true, cx)))
            .on_action(cx.listener(|ws, _: &PageUp, _, cx| ws.move_cursor(-20 * ws.line_step(), false, cx)))
            .on_action(cx.listener(|ws, _: &PageDown, _, cx| ws.move_cursor(20 * ws.line_step(), false, cx)))
            .on_action(cx.listener(|ws, _: &MoveLeft, _, cx| {
                if ws.line_step() > 1 || ws.view_level() != ek_core::ViewLevel::Details {
                    ws.move_cursor(-1, false, cx)
                }
            }))
            .on_action(cx.listener(|ws, _: &MoveRight, _, cx| {
                if ws.line_step() > 1 || ws.view_level() != ek_core::ViewLevel::Details {
                    ws.move_cursor(1, false, cx)
                }
            }))
            .on_action(cx.listener(|ws, _: &ZoomIn, _, cx| ws.zoom(1, cx)))
            .on_action(cx.listener(|ws, _: &ZoomOut, _, cx| ws.zoom(-1, cx)))
            .on_action(cx.listener(|ws, _: &ZoomReset, _, cx| ws.set_view(ek_core::ViewLevel::Details, cx)))
            .on_action(cx.listener(|ws, _: &First, _, cx| ws.move_cursor(-1_000_000, false, cx)))
            .on_action(cx.listener(|ws, _: &Last, _, cx| ws.move_cursor(1_000_000, false, cx)))
            .on_action(cx.listener(|ws, _: &QuickLook, _, cx| ws.toggle_quick_look(cx)))
            .on_action(cx.listener(|ws, _: &OpenSelected, _, cx| {
                // Enter in the conflict dialog = its default button, "Zastąp" (like Windows).
                if ws.conflict.is_some() {
                    ws.resolve_conflict(ConflictChoice::Replace, cx);
                    return;
                }
                ws.pane.quick_look = false;
                let Some(v) = ws.active_view() else { return };
                let sel = ws.tabs.active_tab().selection.paths();
                let entries: Vec<Entry> = sel.iter().filter_map(|p| v.position_of(p).and_then(|i| v.entry(i).cloned())).collect();
                if let [one] = entries.as_slice() {
                    ws.open_entry(one, cx);
                } else {
                    for e in entries.iter().filter(|e| !e.is_dir()) {
                        open_bg(e.path.to_path_buf(), cx);
                    }
                }
            }))
            .on_action(cx.listener(|ws, _: &ClearSelection, _, cx| {
                if ws.conflict.is_some() {
                    ws.resolve_conflict(ConflictChoice::Cancel, cx);
                    return;
                }
                if ws.pick.is_some() {
                    ws.cancel_pick(cx);
                    return;
                }
                if ws.report.take().is_some() {
                    cx.notify();
                    return;
                }
                if ws.disk_map.is_some() {
                    ws.close_disk_map(cx);
                    return;
                }
                ws.tidy = None;
                // Esc first closes the quick look, the next one clears the selection.
                if std::mem::take(&mut ws.pane.quick_look) {
                    cx.notify();
                    return;
                }
                ws.tabs.active_tab_mut().selection.clear();
                ws.menu = None;
                ws.confirm = None;
                cx.notify()
            }))
    }
}
