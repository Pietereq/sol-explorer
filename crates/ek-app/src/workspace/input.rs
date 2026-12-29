//! Path bar, search box and type-to-jump.
use super::*;

impl Workspace {
    // ---------- path bar & filter ----------

    pub fn begin_path_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cur = self.current_dir().to_string_lossy().into_owned();
        let len = cur.len();
        self.path_input.update(cx, |i, cx| i.set_text(cur, Some(0..len), cx));
        self.path_editing = true;
        self.path_input.read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(super) fn on_path_input(&mut self, _: &Entity<TextInput>, ev: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            InputEvent::Submit(t) => {
                let raw = t.trim().trim_matches('"').to_string();
                self.path_editing = false;
                self.list_focus.focus(window, cx);
                if raw.eq_ignore_ascii_case("ten komputer") || raw.eq_ignore_ascii_case("this pc") {
                    self.navigate(PathBuf::new(), cx);
                    return;
                }
                let p = expand(&raw);
                // is_dir on an unreachable share can block for the SMB timeout.
                let probe = cx.background_spawn({
                    let p = p.clone();
                    async move { (p.is_dir(), p.is_file()) }
                });
                self._bg.push(cx.spawn(async move |this, cx| {
                    let (is_dir, is_file) = probe.await;
                    let _ = this.update(cx, |ws, cx| {
                        if is_dir {
                            ws.navigate(p, cx);
                        } else if is_file {
                            open_bg(p, cx);
                        } else {
                            ws.warnings.push(ek_core::trf!("Nie znaleziono: {raw}", "Not found: {raw}"));
                        }
                        cx.notify();
                    });
                }));
                cx.notify();
            }
            InputEvent::Cancel => {
                self.path_editing = false;
                self.list_focus.focus(window, cx);
                cx.notify();
            }
            _ => {}
        }
    }

    pub(super) fn on_filter_input(&mut self, _: &Entity<TextInput>, ev: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            InputEvent::Changed(t) => {
                self.tabs.active_tab_mut().filter = t.to_string();
                let id = self.active_id();
                self.recompute(id, cx);
                self.update_deep(id, cx);
            }
            InputEvent::Submit(_) => self.list_focus.focus(window, cx),
            InputEvent::Cancel => {
                self.filter_input.update(cx, |i, cx| i.set_text("", None, cx));
                self.tabs.active_tab_mut().filter.clear();
                let id = self.active_id();
                self.recompute(id, cx);
                self.update_deep(id, cx);
                self.list_focus.focus(window, cx);
            }
            InputEvent::Blur => {}
        }
    }

    pub fn toggle_filter_subfolders(&mut self, cx: &mut Context<Self>) {
        self.settings.filter_subfolders = !self.settings.filter_subfolders;
        self.save_settings();
        let id = self.active_id();
        self.update_deep(id, cx);
        cx.notify();
    }

    /// Start (or stop) looking for the search box's text in subfolders of tab `tab_id`.
    pub fn update_deep(&mut self, tab_id: u64, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.tabs.iter().find(|t| t.id == tab_id) else { return };
        let query = tab.filter.trim().to_string();
        let (on, show_hidden) = (self.settings.filter_subfolders, self.settings.show_hidden);
        let Some(view) = self.views.get_mut(&tab_id) else { return };
        let real = !view.is_this_pc() && !ek_core::virt::is_virtual(&view.dir);
        if !(on && real && deep_worth_it(&query)) {
            if view.deep_busy || !view.deep.is_empty() || !view.deep_query.is_empty() {
                view.clear_deep();
                self.recompute(tab_id, cx);
            }
            return;
        }
        if view.deep_query == query {
            return;
        }
        let had = !view.deep.is_empty();
        view.clear_deep();
        view.deep_query = query.clone();
        view.deep_busy = true;
        let cancel = view.deep_cancel.clone();
        let root = view.dir.clone();
        if had {
            self.recompute(tab_id, cx);
        }
        cx.notify();
        let view = self.views.get_mut(&tab_id).expect("view");
        view.deep_task = Some(cx.spawn(async move |this, cx| {
            // Wait until typing pauses.
            cx.background_executor().timer(Duration::from_millis(220)).await;
            if cancel.is_cancelled() {
                return;
            }
            let (tx, mut rx) = mpsc::unbounded::<Vec<Entry>>();
            let c = cancel.clone();
            std::thread::spawn(move || {
                ek_core::deep::find_below(&root, &query, show_hidden, DEEP_MAX, &c, &mut |b, _| {
                    if !b.is_empty() {
                        let _ = tx.unbounded_send(b);
                    }
                });
            });
            while let Some(first) = rx.next().await {
                let mut batch = first;
                while let Ok(mut more) = rx.try_recv() {
                    batch.append(&mut more);
                }
                let ok = this.update(cx, |ws, cx| {
                    if let Some(v) = ws.views.get_mut(&tab_id).filter(|_| !cancel.is_cancelled()) {
                        v.deep.append(&mut batch);
                        ws.recompute(tab_id, cx);
                    }
                });
                if ok.is_err() {
                    return;
                }
                // At most a few re-sorts per second while results pour in.
                cx.background_executor().timer(Duration::from_millis(120)).await;
            }
            let _ = this.update(cx, |ws, cx| {
                if let Some(v) = ws.views.get_mut(&tab_id).filter(|_| !cancel.is_cancelled()) {
                    v.deep_busy = false;
                }
                cx.notify();
            });
        }));
    }

    /// Letters typed in the list jump to the first matching name.
    pub fn type_to_jump(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let m = &ev.keystroke.modifiers;
        if m.control || m.alt || m.platform {
            return false;
        }
        let Some(ch) = ev.keystroke.key_char.as_deref() else { return false };
        if ch.chars().count() != 1 || ch.chars().any(char::is_control) {
            return false;
        }
        if self.type_buffer.1.elapsed() > Duration::from_millis(800) {
            self.type_buffer.0.clear();
        }
        self.type_buffer.0.push_str(&ch.to_lowercase());
        self.type_buffer.1 = Instant::now();
        let needle = self.type_buffer.0.clone();
        let Some(view) = self.active_view() else { return false };
        let hit = view.display_positions().into_iter().find(|&i| view.entry(i).is_some_and(|e| e.name.to_lowercase().starts_with(&needle)));
        if let Some(i) = hit {
            let p = view.entry(i).map(|e| e.path.clone());
            self.scroll_to_pos(i);
            if let Some(p) = p {
                self.click_entry(p, false, false, cx);
            }
        }
        true
    }
}
