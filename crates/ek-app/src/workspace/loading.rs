//! Listing folders, live refresh, sort order and folder sizes.
use super::*;

impl Workspace {
    // ---------- loading ----------

    /// Open `dir` in tab `tab_id` (navigation): fresh view, folder watcher, listing.
    pub fn load(&mut self, tab_id: u64, dir: PathBuf, cx: &mut Context<Self>) {
        // Leaving a folder: drop its pending size scans so the new folder's come first.
        if tab_id == self.active_id() {
            self.sizes.cancel_all();
        }
        self.restore_view(tab_id, &dir);
        let mut view = FolderView::new(dir.clone());
        if view.is_this_pc() {
            view.all = drive_entries(&self.drives);
            self.views.insert(tab_id, view);
            self.recompute(tab_id, cx);
            self.refresh_drives(cx);
            return;
        }
        if ek_core::virt::is_virtual(&dir) {
            self.views.insert(tab_id, view);
            self.start_listing(tab_id, dir, false, cx);
            cx.notify();
            return;
        }
        // Live refresh on changes.
        let wc = CancelToken::new();
        view.watch_cancel = Some(wc.clone());
        let (wtx, mut wrx) = mpsc::unbounded::<()>();
        ek_shell::watch(&dir, wc, move || {
            let _ = wtx.unbounded_send(());
        });
        self._bg.retain(|t| !t.is_ready());
        let watched = dir.clone();
        self._bg.push(cx.spawn(async move |this, cx| {
            while wrx.next().await.is_some() {
                while let Ok(()) = wrx.try_recv() {}
                let ok = this.update(cx, |ws, cx| {
                    // Only this folder's (and its ancestors') totals changed.
                    ws.sizes.invalidate_shallow(&watched);
                    ws.reload_dir(&watched, cx);
                });
                if ok.is_err() {
                    break;
                }
            }
        }));
        self.views.insert(tab_id, view);
        self.start_listing(tab_id, dir, false, cx);
        cx.notify();
    }

    /// List `dir` on a background thread. With `refresh`, entries go to `staging` and replace
    /// the current list only when the listing is complete.
    pub(super) fn start_listing(&mut self, tab_id: u64, dir: PathBuf, refresh: bool, cx: &mut Context<Self>) {
        let Some(view) = self.views.get_mut(&tab_id) else { return };
        view.cancel.cancel();
        view.cancel = CancelToken::new();
        view.staging = refresh.then(Vec::new);
        view.error = None;
        view.loading = !refresh;
        let (tx, mut rx) = mpsc::unbounded::<ListEvent>();
        let cancel = view.cancel.clone();
        let virt = ek_core::virt::Virtual::parse(&dir);
        let inputs = crate::results::Inputs { labels: self.labels.clone() };
        std::thread::spawn(move || match virt {
            Some(v) => crate::results::produce(
                v,
                inputs,
                &cancel,
                Arc::new(move |ev| {
                    let _ = tx.unbounded_send(ev);
                }),
            ),
            None => list_dir(&dir, 2048, &cancel, &mut |ev| {
                let _ = tx.unbounded_send(ev);
            }),
        });
        view._task = Some(cx.spawn(async move |this, cx| {
            while let Some(first) = rx.next().await {
                let mut batch = vec![first];
                while let Ok(ev) = rx.try_recv() {
                    batch.push(ev);
                }
                if this.update(cx, |ws, cx| ws.apply_list(tab_id, batch, cx)).is_err() {
                    break;
                }
            }
        }));
    }

    /// Re-read the drive list off the UI thread (offline network drives can block for long).
    pub fn refresh_drives(&mut self, cx: &mut Context<Self>) {
        let task = cx.background_spawn(async { platform::drives() });
        self._bg.push(cx.spawn(async move |this, cx| {
            let drives = task.await;
            let _ = this.update(cx, |ws, cx| {
                ws.drives = drives;
                let ids: Vec<u64> = ws.views.iter().filter(|(_, v)| v.is_this_pc()).map(|(id, _)| *id).collect();
                for id in ids {
                    if let Some(v) = ws.views.get_mut(&id) {
                        v.all = drive_entries(&ws.drives);
                    }
                    ws.recompute(id, cx);
                }
                cx.notify();
            });
        }));
    }

    /// Reload every open tab showing `dir`, keeping the current list (and scroll) until done.
    pub fn reload_dir(&mut self, dir: &Path, cx: &mut Context<Self>) {
        // Its subfolders may have changed: the tree lists it again when shown.
        self.tree.invalidate(dir);
        let ids: Vec<u64> = self.views.iter().filter(|(_, v)| v.dir == dir).map(|(id, _)| *id).collect();
        for id in ids {
            if dir.as_os_str().is_empty() {
                self.refresh_drives(cx);
            } else {
                self.start_listing(id, dir.to_path_buf(), true, cx);
            }
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let d = self.current_dir();
        self.sizes.invalidate(&d);
        self.reload_dir(&d, cx);
    }

    pub(super) fn apply_list(&mut self, tab_id: u64, events: Vec<ListEvent>, cx: &mut Context<Self>) {
        let Some(view) = self.views.get_mut(&tab_id) else { return };
        let mut done = false;
        let refreshing = view.staging.is_some();
        for ev in events {
            match ev {
                ListEvent::Batch(mut b) => match view.staging.as_mut() {
                    Some(st) => st.append(&mut b),
                    None => view.all.append(&mut b),
                },
                ListEvent::Notes(n) => view.notes.extend(n.into_iter().map(|(p, t)| (Arc::from(p.as_path()), t))),
                ListEvent::Status(t) => {
                    view.status = Some(t);
                    cx.notify();
                }
                ListEvent::Done { .. } => done = true,
                ListEvent::Error(e) => {
                    view.error = Some(e);
                    done = true;
                }
            }
        }
        if done {
            view.loading = false;
            view.status = None;
            if let Some(st) = view.staging.take() {
                if view.error.is_none() {
                    view.all = st;
                }
            }
        } else if refreshing {
            return; // keep showing the old list until the refresh is complete
        }
        // Small folders: sort every batch; large ones only when finished.
        if done || view.all.len() <= 5000 || !view.deep.is_empty() {
            self.recompute(tab_id, cx);
        } else {
            let v = self.views.get_mut(&tab_id).expect("view");
            let start = v.visible.len();
            v.visible.extend(start..v.all.len());
            v.rev += 1;
            cx.notify();
        }
        if done {
            if let Some(p) = self.pending_rename.take() {
                self.begin_rename_path(&p, cx);
            }
            if self.pending_select.as_ref().is_some_and(|(id, _)| *id == tab_id) {
                if let Some((_, p)) = self.pending_select.take() {
                    self.select_path(tab_id, &p, cx);
                }
            }
        }
    }

    /// Recompute visible order (hidden/filter/sort). Large folders are sorted in the background.
    pub fn recompute(&mut self, tab_id: u64, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.tabs.iter().find(|t| t.id == tab_id) else { return };
        let (filter, sort, show_hidden) = (tab.filter.clone(), tab.sort, self.settings.show_hidden);
        let Some(view) = self.views.get_mut(&tab_id) else { return };
        let sizes = self.sizes.clone();
        let dir_size = move |p: &Path| match sizes.state(p) {
            SizeState::Done(n) | SizeState::Partial(n) => Some(n),
            _ => None,
        };
        let combined = view.combined();
        if combined.len() <= 5000 {
            view.visible = visible_indices(&combined, &filter, show_hidden, sort, &dir_size);
            if let Some(t) = self.tabs.tabs.iter_mut().find(|t| t.id == tab_id) {
                let entries: Vec<Entry> = view.visible.iter().map(|&i| combined[i].clone()).collect();
                t.selection.retain_existing(&entries);
            }
            self.regroup(tab_id, cx);
            return;
        }
        let all = combined;
        view.sort_task = Some(cx.spawn(async move |this, cx| {
            let order = cx
                .background_spawn(async move { visible_indices(&all, &filter, show_hidden, sort, &dir_size) })
                .await;
            let _ = this.update(cx, |ws, cx| {
                if let Some(v) = ws.views.get_mut(&tab_id) {
                    v.visible = order;
                }
                ws.regroup(tab_id, cx);
            });
        }));
    }

    // ---------- folder sizes ----------

    pub(super) fn listen_sizes(&mut self, cx: &mut Context<Self>) {
        let rx = self.sizes.subscribe();
        let (tx, mut arx) = mpsc::unbounded::<()>();
        std::thread::spawn(move || {
            while rx.recv().is_ok() {
                while rx.try_recv().is_ok() {}
                if tx.unbounded_send(()).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50)); // at most ~20 repaints/s
            }
        });
        self._bg.push(cx.spawn(async move |this, cx| {
            while arx.next().await.is_some() {
                while let Ok(()) = arx.try_recv() {}
                if this
                    .update(cx, |ws, cx| {
                        ws.resort_by_size(cx);
                        cx.notify()
                    })
                    .is_err() {
                    break;
                }
            }
        }));
    }

    /// New folder sizes arrived: lists sorted by size get their order right, but not
    /// more often than every 700 ms, and never while a name is being typed.
    fn resort_by_size(&mut self, cx: &mut Context<Self>) {
        let by_size = |ws: &Self| -> Vec<u64> {
            ws.tabs.tabs.iter().filter(|t| t.sort.key == ek_core::SortKey::Size && ws.views.contains_key(&t.id)).map(|t| t.id).collect()
        };
        if self.size_sort.is_some() || by_size(self).is_empty() {
            return;
        }
        self.size_sort = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(700)).await;
                let waiting = this.update(cx, |ws, cx| {
                    if ws.renaming.is_some() {
                        return true;
                    }
                    for id in by_size(ws) {
                        ws.recompute(id, cx);
                    }
                    ws.size_sort = None;
                    false
                });
                if !matches!(waiting, Ok(true)) {
                    break;
                }
            }
        }));
    }

    pub(super) fn drive_kind(&mut self, p: &Path) -> DriveKind {
        let root: PathBuf = p.components().take(2).collect();
        *self.drive_kinds.entry(root.clone()).or_insert_with(|| ek_shell::drive_kind(&root))
    }

    /// Called while rendering rows: ask for sizes of visible folders (policy permitting).
    pub fn request_sizes(&mut self, dirs: Vec<PathBuf>) {
        let mut auto = Vec::new();
        let mut skip = Vec::new();
        for d in dirs.into_iter().filter(|d| !ek_core::virt::is_virtual(d)) {
            let kind = self.drive_kind(&d);
            if self.policy.should_auto(&d, kind) {
                auto.push(d);
            } else {
                skip.push(d);
            }
        }
        if !skip.is_empty() {
            self.sizes.mark_skipped(skip);
        }
        if !auto.is_empty() {
            self.sizes.request(auto, Priority::Visible);
        }
    }

    pub fn compute_sizes_now(&mut self, paths: Vec<PathBuf>) {
        self.sizes.request(paths, Priority::Visible);
    }
}
