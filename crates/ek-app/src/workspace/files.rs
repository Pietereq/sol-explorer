//! File operations: planning, conflicts, jobs, clipboard, renaming.
use super::*;

impl Workspace {
    // ---------- file operations ----------

    /// Start a file operation. Copies and moves whose names are taken at the
    /// destination ask first (once for all of them). Looking for taken names happens in
    /// the background: a big folder or a slow network must not freeze the window.
    pub fn submit(&mut self, op: Op, label: String, cx: &mut Context<Self>) {
        let dest = op.dest.clone().filter(|_| matches!(op.kind, OpKind::Copy | OpKind::Move));
        let Some(dest) = dest else {
            self.submit_now(op.clone(), vec![op], label, Vec::new(), 0);
            return;
        };
        self.scanning += 1;
        let sources = op.sources.clone();
        let scan = cx.background_spawn(async move { ek_core::conflict::scan(&sources, &dest, 50_000) });
        self._bg.retain(|t| !t.is_ready());
        self._bg.push(cx.spawn(async move |this, cx| {
            let plan = scan.await;
            let _ = this.update(cx, |ws, cx| {
                ws.scanning -= 1;
                if plan.clashes.is_empty() {
                    // Folders meeting folders merge, like Windows does; nothing to ask.
                    ws.submit_plan(op, label, &plan, &[], cx);
                } else {
                    let answers = vec![None; plan.clashes.len()];
                    ws.conflicts_waiting.push_back(ConflictAsk { op, label, plan, answers, cursor: 0, apply_all: false });
                    ws.next_conflict();
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Ask about the next operation, unless one is being asked about.
    fn next_conflict(&mut self) {
        if self.conflict.is_none() {
            self.conflict = self.conflicts_waiting.pop_front();
        }
    }

    pub fn new_group(&mut self) -> u64 {
        self.last_group += 1;
        self.last_group
    }

    fn submit_plan(&mut self, op: Op, label: String, plan: &ek_core::conflict::Plan, answers: &[ek_core::conflict::Resolution], cx: &mut Context<Self>) {
        let ops = ek_core::conflict::expand(&op.kind, plan, answers);
        let notes = plan.notes(answers);
        let skipped = answers.iter().filter(|a| **a == ek_core::conflict::Resolution::Skip).count();
        if !ops.is_empty() {
            self.submit_now(op, ops, label, notes, skipped);
        } else if notes.len() > skipped {
            // Nothing could be copied at all: say why.
            self.report = Some(Report { label, issues: notes });
        }
        cx.notify();
    }

    /// Queue `ops` as one job that carries out `op`. `notes` are already known gaps,
    /// `skipped` of them the user's own choice.
    fn submit_now(&mut self, op: Op, ops: Vec<Op>, label: String, notes: Vec<String>, skipped: usize) {
        let id = self.jobs.submit_all(ops.clone(), notes);
        self.job_list.push(JobInfo {
            id,
            label,
            total: None,
            done: 0,
            current: String::new(),
            finished_at: None,
            error: None,
            op,
            ops,
            skipped,
            issues: Vec::new(),
            started_at: Instant::now(),
            paused: false,
            lockers: Vec::new(),
            cancelled: false,
            extract: None,
        });
    }

    /// The user's answer to the conflict dialog: for the item being asked about, or
    /// for every one left when "apply to all" is ticked.
    pub fn resolve_conflict(&mut self, choice: ConflictChoice, cx: &mut Context<Self>) {
        use ek_core::conflict::Resolution as R;
        let Some(mut ask) = self.conflict.take() else { return };
        if choice == ConflictChoice::Cancel {
            self.next_conflict();
            cx.notify();
            return;
        }
        let decide = |c: &ek_core::conflict::Clash| match choice {
            ConflictChoice::Replace => R::Replace,
            ConflictChoice::Skip => R::Skip,
            ConflictChoice::IfNewer => c.if_newer(),
            _ => R::KeepBoth,
        };
        let end = if ask.apply_all { ask.answers.len() } else { (ask.cursor + 1).min(ask.answers.len()) };
        for i in ask.cursor..end {
            ask.answers[i] = Some(decide(&ask.plan.clashes[i]));
        }
        ask.cursor = end;
        if ask.cursor < ask.answers.len() {
            self.conflict = Some(ask);
        } else {
            let answers: Vec<R> = ask.answers.iter().map(|a| a.unwrap_or(R::KeepBoth)).collect();
            let replaced: Vec<(PathBuf, PathBuf)> = ask
                .plan
                .clashes
                .iter()
                .zip(&answers)
                .filter(|(_, a)| **a == R::Replace)
                .map(|(c, _)| (c.src.clone(), c.target.clone()))
                .collect();
            self.next_conflict();
            if ek_core::replace_destroys_source(&ask.op.sources, &replaced) {
                return self.warn(ek_core::tr("Nie można zastąpić: zastępowany element zawiera to, co kopiujesz lub przenosisz.", "Cannot replace: the item being replaced contains what you are copying or moving."), cx);
            }
            self.submit_plan(ask.op, ask.label, &ask.plan, &answers, cx);
        }
        cx.notify();
    }

    pub fn toggle_conflict_all(&mut self, cx: &mut Context<Self>) {
        if let Some(c) = self.conflict.as_mut() {
            c.apply_all = !c.apply_all;
            cx.notify();
        }
    }

    pub fn retry_job(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(i) = self.job_list.iter().position(|j| j.id == id) else { return };
        let j = self.job_list.remove(i);
        if let Some(mut run) = j.extract {
            run.restart();
            self.run_archive_job(run, j.label, cx);
            return;
        }
        // What was already moved or deleted is done.
        let mut op = j.op;
        let had = op.sources.len();
        op.sources.retain(|p| std::fs::symlink_metadata(p).is_ok());
        if op.sources.is_empty() && had > 0 {
            return self.warn(ek_core::tr("Tych plików już tam nie ma.", "Those files are no longer there."), cx);
        }
        self.submit(op, j.label, cx);
        cx.notify();
    }

    pub fn toggle_pause(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(j) = self.job_list.iter_mut().find(|j| j.id == id) {
            j.paused = !j.paused;
            match &j.extract {
                Some(run) if j.paused => run.cancel.pause(),
                Some(run) => run.cancel.resume(),
                None => self.jobs.set_paused(id, j.paused),
            }
        }
        cx.notify();
    }

    pub fn dismiss_job(&mut self, id: u64, cx: &mut Context<Self>) {
        self.job_list.retain(|j| j.id != id);
        cx.notify();
    }

    /// Ask a program that holds files open to close (or end it), then retry.
    pub fn close_locker(&mut self, job: u64, pid: u32, force: bool, cx: &mut Context<Self>) {
        let r = if force { ek_shell::locks::kill_program(pid) } else { ek_shell::locks::close_program(pid) };
        if let Err(e) = r {
            self.warnings.push(e);
        }
        // Give it a moment to let go of the files, then look again.
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1200)).await;
            let _ = this.update(cx, |ws, cx| ws.look_for_lockers(job, cx));
        })
        .detach();
        cx.notify();
    }

    pub(super) fn look_for_lockers(&mut self, job: u64, cx: &mut Context<Self>) {
        let Some(j) = self.job_list.iter().find(|j| j.id == job) else { return };
        let paths = j.op.sources.clone();
        cx.spawn(async move |this, cx| {
            let lockers = cx.background_spawn(async move { ek_shell::locks::who_locks(&paths) }).await;
            let _ = this.update(cx, |ws, cx| {
                if let Some(j) = ws.job_list.iter_mut().find(|j| j.id == job) {
                    j.lockers = lockers;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn listen_jobs(&mut self, cx: &mut Context<Self>) {
        let rx = self.jobs.subscribe();
        let (tx, mut arx) = mpsc::unbounded::<JobEvent>();
        std::thread::spawn(move || {
            while let Ok(ev) = rx.recv() {
                if tx.unbounded_send(ev).is_err() {
                    break;
                }
            }
        });
        self._bg.push(cx.spawn(async move |this, cx| {
            while let Some(ev) = arx.next().await {
                if this.update(cx, |ws, cx| ws.on_job_event(ev, cx)).is_err() {
                    break;
                }
            }
        }));
    }

    pub(super) fn on_job_event(&mut self, ev: JobEvent, cx: &mut Context<Self>) {
        let find = |list: &mut Vec<JobInfo>, id: u64| list.iter_mut().position(|j| j.id == id);
        match ev {
            JobEvent::Started { id, total_bytes } => {
                if let Some(i) = find(&mut self.job_list, id) {
                    self.job_list[i].total = total_bytes;
                }
            }
            JobEvent::Progress { id, done_bytes, current } => {
                if let Some(i) = find(&mut self.job_list, id) {
                    self.job_list[i].done = done_bytes;
                    self.job_list[i].current = current.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                }
            }
            JobEvent::Finished { id, affected_dirs, issues } => self.finish_job(id, None, affected_dirs, issues, cx),
            JobEvent::Failed { id, error, affected_dirs, issues } => {
                self.finish_job(id, Some(error), affected_dirs, issues, cx);
                self.look_for_lockers(id, cx);
            }
            JobEvent::Cancelled { id } => {
                if let Some(j) = self.job_list.iter_mut().find(|j| j.id == id) {
                    j.cancelled = true;
                }
                self.finish_job(id, Some(ek_core::tr("Anulowano", "Cancelled").into()), vec![], vec![], cx)
            }
        }
        cx.notify();
    }

    pub(crate) fn finish_job(&mut self, id: u64, error: Option<String>, dirs: Vec<PathBuf>, issues: Vec<String>, cx: &mut Context<Self>) {
        // What it did, for Ctrl+Z (also the part done before a failure or cancel).
        let steps = self.jobs.take_steps(id);
        let mut done_ops = Vec::new();
        let mut label = String::new();
        if let Some(j) = self.job_list.iter_mut().find(|j| j.id == id) {
            j.finished_at = Some(Instant::now());
            label = j.label.clone();
            if error.is_none() {
                done_ops = j.ops.clone();
            }
            if !j.cancelled && (error.is_some() || issues.len() > j.skipped) {
                let first = error.as_deref().unwrap_or_default();
                ek_core::log::write(&format!("{label}: {first} [{}]", issues.iter().take(20).cloned().collect::<Vec<_>>().join(" | ")));
            }
            j.error = error;
            j.issues = issues;
        }
        // A finished move leaves nothing to paste.
        if let Some(j) = self.job_list.iter().find(|j| j.id == id && j.error.is_none() && j.extract.is_none() && j.op.kind == OpKind::Move) {
            let moved = j.op.sources.clone();
            cx.background_spawn(async move { ek_shell::clipboard_clear_cut(&moved) }).detach();
        }
        // Tags follow renamed / moved items and go away with deleted ones.
        let mut tags = false;
        if !self.labels.is_empty() {
            for op in &done_ops {
                tags |= self.labels.apply_op(op);
            }
            if done_ops.is_empty() {
                // Failed or cancelled half way: only what really moved.
                for s in &steps {
                    if let ek_core::undo::Step::Move { now, before } = s
                        && !now.to_string_lossy().to_lowercase().contains("$recycle.bin")
                        && !before.to_string_lossy().is_empty()
                    {
                        self.labels.moved(before, now);
                        tags = true;
                    }
                }
            }
        }
        if tags {
            self.labels_changed(cx);
        }
        let group = self.new_group();
        self.undo.push(group, &label, steps);
        for d in &dirs {
            self.sizes.invalidate(d);
            self.reload_dir(d, cx);
        }
        // Finished jobs show their summary for a few seconds; failed ones stay until
        // dismissed or retried (cancelled ones go quickly).
        self._bg.retain(|t| !t.is_ready());
        self._bg.push(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(JOB_SUMMARY_FOR + Duration::from_millis(100)).await;
            let _ = this.update(cx, |ws, cx| {
                ws.job_list.retain(|j| match (j.finished_at, &j.error) {
                    (None, _) => true,
                    // Something was left out: stays until the user has seen it.
                    (Some(_), None) if j.issues.len() > j.skipped => true,
                    (Some(_), Some(_)) if !j.cancelled => true,
                    (Some(t), _) => t.elapsed() < JOB_SUMMARY_FOR,
                });
                cx.notify();
            });
        }));
    }

    /// Files dropped from anywhere (other apps or this window) onto `target`.
    pub fn handle_drop(&mut self, paths: Vec<PathBuf>, target: PathBuf, window: &Window, cx: &mut Context<Self>) {
        if target.as_os_str().is_empty() || ek_core::virt::is_virtual(&target) || paths.is_empty() {
            return;
        }
        let m = window.modifiers();
        let keys = ek_shell::DragKeys { ctrl: m.control, shift: m.shift, alt: m.alt };
        let effect = ek_shell::default_drop_effect(&paths, &target, keys);
        if let Some(op) = crate::dnd::drop_op(&paths, &target, effect) {
            let n = op.sources.len();
            let verb = match op.kind {
                OpKind::Move => ek_core::tr("Przenoszenie", "Moving"),
                OpKind::Shortcut => ek_core::tr("Tworzenie skrótu:", "Creating shortcuts:"),
                _ => ek_core::tr("Kopiowanie", "Copying"),
            };
            self.submit(op, format!("{verb} {n} {}", elements(n)), cx);
        }
        cx.notify();
    }

    pub fn copy(&mut self, cut: bool, cx: &mut Context<Self>) {
        if is_this_pc(self) || self.copy_from_archive(cx) {
            return;
        }
        let paths = self.selected_paths();
        if !paths.is_empty() {
            match ek_shell::clipboard_set_files(&paths, cut) {
                // Cut items fade until pasted or until something else is copied.
                Ok(()) if cut => self.cut.set(&paths, ek_shell::clipboard_sequence()),
                Ok(()) => self.cut.clear(),
                Err(e) => self.warnings.push(e),
            }
            cx.notify();
        }
    }

    pub fn paste(&mut self, cx: &mut Context<Self>) {
        let dest = self.current_dir();
        if dest.as_os_str().is_empty() || ek_core::virt::is_virtual(&dest) {
            return;
        }
        // GetClipboardData may wait on the source app's delayed rendering.
        let read = cx.background_spawn(async { ek_shell::clipboard_get_files() });
        self._bg.push(cx.spawn(async move |this, cx| {
            let Some((paths, cut)) = read.await else { return };
            if paths.is_empty() {
                return;
            }
            let _ = this.update(cx, |ws, cx| {
                if cut {
                    ws.cut.clear();
                }
                let n = paths.len();
                let kind = if cut { OpKind::Move } else { OpKind::Copy };
                let label = format!("{} {} {}", if cut { ek_core::tr("Przenoszenie", "Moving") } else { ek_core::tr("Kopiowanie", "Copying") }, n, elements(n));
                ws.submit(Op { kind, sources: paths, dest: Some(dest) }, label, cx);
                cx.notify();
            });
        }));
    }

    pub fn delete(&mut self, permanent: bool, cx: &mut Context<Self>) {
        if is_this_pc(self) || self.current_archive().is_some() {
            return;
        }
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        let n = paths.len();
        let wiped = self.groups_wiped_out(&paths);
        if wiped > 0 {
            let kind = if permanent { OpKind::DeletePermanent } else { OpKind::Recycle };
            self.confirm = Some(Confirm {
                text: ek_core::trf!("Zaznaczone są WSZYSTKIE kopie w {wiped} grupach duplikatów — z tych plików nie zostanie żaden. Usunąć {n} {}?", "ALL copies are selected in {wiped} duplicate groups: none of those files will be left. Delete {n} {}?", elements(n)),
                op: Op { kind, sources: paths, dest: None },
            });
        } else if permanent {
            self.confirm = Some(Confirm {
                text: ek_core::trf!("Usunąć trwale {n} {}? Tego nie da się cofnąć.", "Permanently delete {n} {}? This cannot be undone.", elements(n)),
                op: Op { kind: OpKind::DeletePermanent, sources: paths, dest: None },
            });
        } else if self.settings.confirm_recycle {
            self.confirm = Some(Confirm {
                text: ek_core::trf!("Przenieść {n} {} do Kosza?", "Move {n} {} to the Recycle Bin?", elements(n)),
                op: Op { kind: OpKind::Recycle, sources: paths, dest: None },
            });
        } else {
            self.submit(Op { kind: OpKind::Recycle, sources: paths, dest: None }, ek_core::trf!("Do Kosza: {n} {}", "To Recycle Bin: {n} {}", elements(n)), cx);
        }
        cx.notify();
    }

    pub fn confirm_yes(&mut self, cx: &mut Context<Self>) {
        if let Some(c) = self.confirm.take() {
            let label = match c.op.kind {
                OpKind::DeletePermanent => ek_core::tr("Usuwanie", "Deleting").to_string(),
                _ => ek_core::tr("Do Kosza", "To Recycle Bin").to_string(),
            };
            self.submit(c.op, label, cx);
        }
        cx.notify();
    }

    pub fn new_folder(&mut self, cx: &mut Context<Self>) {
        let dir = self.current_dir();
        if dir.as_os_str().is_empty() || ek_core::virt::is_virtual(&dir) {
            return;
        }
        let name = unique_name(&dir, ek_core::tr("Nowy folder", "New folder"));
        self.pending_rename = Some(dir.join(&name));
        self.submit(Op { kind: OpKind::NewFolder { name }, sources: vec![], dest: Some(dir) }, ek_core::tr("Nowy folder", "New folder").into(), cx);
        cx.notify();
    }

    /// Create an empty "Nowy dokument tekstowy.txt" off the UI thread, then rename it inline.
    pub fn new_text_file(&mut self, cx: &mut Context<Self>) {
        let dir = self.current_dir();
        if dir.as_os_str().is_empty() || ek_core::virt::is_virtual(&dir) {
            return;
        }
        let task = cx.background_spawn(async move {
            let name = unique_name(&dir, ek_core::tr("Nowy dokument tekstowy.txt", "New text document.txt"));
            let path = dir.join(&name);
            std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map(|_| path).map_err(|e| ek_core::trf!("Nie udało się utworzyć pliku: {e}", "Could not create the file: {e}"))
        });
        self._bg.push(cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |ws, cx| match res {
                Ok(path) => {
                    let group = ws.new_group();
                    ws.undo.push(group, ek_core::tr("Nowy dokument", "New document"), vec![ek_core::undo::Step::Recycle(path.clone())]);
                    ws.pending_rename = Some(path.clone());
                    if let Some(parent) = path.parent() {
                        ws.reload_dir(&parent.to_path_buf(), cx);
                    }
                }
                Err(e) => {
                    ws.warnings.push(e);
                    cx.notify();
                }
            });
        }));
    }

    pub fn begin_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if is_this_pc(self) || self.current_archive().is_some() {
            return;
        }
        if self.selected_paths().len() > 1 {
            self.open_batch_rename(window, cx);
            return;
        }
        let Some(p) = self.selected_paths().pop() else { return };
        self.begin_rename_path(&p, cx);
        self.rename_input.read(cx).focus_handle(cx).focus(window, cx);
    }

    pub(super) fn begin_rename_path(&mut self, p: &Path, cx: &mut Context<Self>) {
        let Some(view) = self.active_view() else { return };
        let Some(ix) = view.position_of(p) else { return };
        let Some(e) = view.entry(ix) else { return };
        let name = e.name.to_string();
        let stem_end = if e.is_dir() { name.len() } else { name.rfind('.').filter(|&i| i > 0).unwrap_or(name.len()) };
        let path = e.path.clone();
        self.scroll_to_pos(ix);
        self.tabs.active_tab_mut().selection.select_only(path.clone());
        self.renaming = Some(path);
        self.rename_error = None;
        self.rename_input.update(cx, |i, cx| i.set_text(name, Some(0..stem_end), cx));
        cx.notify();
    }

    pub(super) fn on_rename_input(&mut self, _: &Entity<TextInput>, ev: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            InputEvent::Changed(t) => {
                self.rename_error = validate_name(t).err().map(|e| e.to_string());
                cx.notify();
            }
            InputEvent::Submit(t) => {
                let Some(path) = self.renaming.clone() else { return };
                if let Err(e) = validate_name(t) {
                    self.rename_error = Some(e.to_string());
                    cx.notify();
                    return;
                }
                let unchanged = path.file_name().is_some_and(|n| n.to_string_lossy() == t.as_ref());
                if !unchanged {
                    self.submit(
                        Op { kind: OpKind::Rename { new_name: t.to_string() }, sources: vec![path.to_path_buf()], dest: None },
                        ek_core::tr("Zmiana nazwy", "Renaming").into(),
                        cx,
                    );
                }
                self.renaming = None;
                self.list_focus.focus(window, cx);
                cx.notify();
            }
            InputEvent::Cancel => {
                self.renaming = None;
                self.list_focus.focus(window, cx);
                cx.notify();
            }
            InputEvent::Blur => {}
        }
    }
}
