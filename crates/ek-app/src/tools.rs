//! Everyday tools: copy path, terminal here, undo, remembered tabs, "tidy this
//! folder", ZIP packing, archive passwords and picking duplicate copies.

use crate::archive_ui::{ExtractRun, Then};
use crate::modal::{Btn, actions, button, modal, title};
use crate::text_input::InputEvent;
use crate::theme::tokens;
use crate::workspace::{Workspace, elements};
use ek_core::organize;
use ek_core::session::Session;
use ek_core::undo;
use ek_core::virt::Virtual;
use gpui::{AnyElement, ClipboardItem, Context, Window, div, prelude::*, px};
use std::path::{Path, PathBuf};

/// Why a password is being asked for, and what to do with it.
pub enum PasswordFor {
    /// A job that failed: run it again.
    Job(ExtractRun, String),
    /// A whole archive whose list itself is locked.
    Archive { file: PathBuf, dest: PathBuf, own_folder: Option<bool> },
}

impl PasswordFor {
    fn file(&self) -> &Path {
        match self {
            PasswordFor::Job(run, _) => &run.file,
            PasswordFor::Archive { file, .. } => file,
        }
    }

    fn had_one(&self) -> bool {
        matches!(self, PasswordFor::Job(run, _) if run.password.is_some())
    }
}

/// "Tidy this folder" waiting for a yes.
pub struct Tidy {
    pub dir: PathBuf,
    pub plan: Vec<organize::Move>,
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string_lossy().into_owned())
}

/// A folder on disk (not "Ten komputer", not a result list).
fn real(dir: &Path) -> bool {
    !dir.as_os_str().is_empty() && !ek_core::virt::is_virtual(dir)
}

impl Workspace {
    // ---------- copy path, terminal ----------

    /// The selected items' paths (or the open folder's), one per line.
    pub fn copy_paths(&mut self, cx: &mut Context<Self>) {
        let mut paths = self.selected_paths();
        if paths.is_empty() {
            paths.push(self.current_dir());
        }
        let text: Vec<String> =
            paths.iter().filter(|p| real(p)).map(|p| p.to_string_lossy().into_owned()).collect();
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text.join("\r\n")));
        }
    }

    /// A terminal in the selected folder, else in the open one.
    pub fn open_terminal_here(&mut self, cx: &mut Context<Self>) {
        let selected = self.selected_paths();
        let dir = match selected.as_slice() {
            [one] if self.active_view().is_some_and(|v| v.position_of(one).and_then(|i| v.entry(i)).is_some_and(|e| e.is_dir())) => one.clone(),
            _ => self.current_dir(),
        };
        if !real(&dir) {
            return;
        }
        let task = cx.background_spawn(async move { ek_shell::open::open_terminal(&dir) });
        self._bg.push(cx.spawn(async move |this, cx| {
            if let Err(e) = task.await {
                let _ = this.update(cx, |ws, cx| ws.warn(e, cx));
            }
        }));
    }

    pub fn warn(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.warnings.push(text.into());
        cx.notify();
    }

    /// Like [`Workspace::warn`], for good news (drawn in the accent colour).
    pub fn info(&mut self, text: String, cx: &mut Context<Self>) {
        self.good_news = Some(text.clone());
        self.warn(text, cx);
    }

    // ---------- undo ----------

    /// Ctrl+Z, or Ctrl+Y with `redo`: does again what Ctrl+Z took back.
    pub fn undo_or_redo(&mut self, redo: bool, window: &Window, cx: &mut Context<Self>) {
        // Ctrl+Z while typing in a box must not touch files.
        if !(self.list_focus.is_focused(window) || self.focus.is_focused(window)) || self.conflict.is_some() || self.confirm.is_some() {
            return;
        }
        if self.busy() {
            return self.warn(ek_core::tr("Poczekaj, aż trwająca operacja się skończy.", "Wait until the running operation finishes."), cx);
        }
        let Some(entry) = self.undo.pop(redo) else {
            return self.warn(
                if redo { ek_core::tr("Nie ma czego ponowić.", "Nothing to redo.") } else { ek_core::tr("Nie ma czego cofać.", "Nothing to undo.") },
                cx,
            );
        };
        self.undoing = true;
        let mut dirs: Vec<PathBuf> = entry
            .steps
            .iter()
            .flat_map(|s| match s {
                undo::Step::Move { now, before } => vec![now.clone(), before.clone()],
                undo::Step::Recycle(p) | undo::Step::RemoveIfEmpty(p) | undo::Step::CreateDir(p) => vec![p.clone()],
            })
            .filter_map(|p| p.parent().map(Path::to_path_buf))
            .collect();
        dirs.sort();
        dirs.dedup();
        let label = entry.label.clone();
        let task = cx.background_spawn(async move {
            let out = undo::run(&entry.steps, &mut |paths| ek_shell::recycle(paths, &Default::default()));
            (entry, out)
        });
        self._bg.push(cx.spawn(async move |this, cx| {
            let (entry, undo::Outcome { moved, errors, inverse }) = task.await;
            let _ = this.update(cx, |ws, cx| {
                ws.undoing = false;
                ws.undo.done(redo, entry, inverse);
                if !ws.labels.is_empty() && !moved.is_empty() {
                    for (from, to) in &moved {
                        ws.labels.moved(from, to);
                    }
                    ws.labels_changed(cx);
                }
                for d in &dirs {
                    ws.sizes.invalidate(d);
                    ws.reload_dir(d, cx);
                }
                if errors.is_empty() {
                    ws.info(if redo { ek_core::trf!("Ponowiono: {label}", "Redone: {label}") } else { ek_core::trf!("Cofnięto: {label}", "Undone: {label}") }, cx);
                } else {
                    for e in errors {
                        ws.warn(e, cx);
                    }
                }
            });
        }));
        cx.notify();
    }

    // ---------- remembered tabs ----------

    /// Write the open tabs when they changed (checked on every frame: cheap).
    pub fn remember_session(&mut self, cx: &mut Context<Self>) {
        if !self.settings.restore_tabs || self.pick.is_some() {
            return;
        }
        let active = self.active_id();
        let mut s = Session::default();
        for t in &self.tabs.tabs {
            let p = t.history.current();
            if !ek_core::virt::is_virtual(p) {
                if t.id == active {
                    s.active = s.tabs.len();
                }
                s.tabs.push(p.to_path_buf());
            }
        }
        if s.tabs.is_empty() || s == self.saved_session {
            return;
        }
        self.saved_session = s.clone();
        let dir = self.settings_dir.clone();
        cx.background_spawn(async move {
            let _ = s.save(&dir);
        })
        .detach();
    }

    pub fn toggle_restore_tabs(&mut self, cx: &mut Context<Self>) {
        self.settings.restore_tabs = !self.settings.restore_tabs;
        self.saved_session = Session::default();
        self.save_settings();
        cx.notify();
    }

    // ---------- ZIP ----------

    /// Pack the selection into a new ZIP in the open folder.
    pub fn pack_zip(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let dir = self.current_dir();
        if !real(&dir) || paths.is_empty() {
            return;
        }
        let stem = match paths.as_slice() {
            [one] if one.is_file() => one.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            [one] => name_of(one),
            _ => name_of(&dir).trim_end_matches([':', '\\']).to_string(),
        };
        let stem = if stem.is_empty() { ek_core::tr("Archiwum", "Archive").to_string() } else { stem };
        let target = dir.join(ek_core::unique_name(&dir, &format!("{stem}.zip")));
        let label = ek_core::trf!("Pakowanie do „{}”", "Compressing to “{}”", name_of(&target));
        let mut run = ExtractRun::new(target.clone(), Vec::new(), target, Then::Nothing);
        run.pack = paths;
        self.run_archive_job(run, label, cx);
    }

    // ---------- passwords ----------

    pub fn ask_password(&mut self, what: PasswordFor, window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.password_input.update(cx, |i, cx| i.set_text("", None, cx));
        self.password_ask = Some(what);
        self.password_needs_focus = true;
        if let Some(w) = window {
            self.focus_password(w, cx);
        }
        cx.notify();
    }

    /// Put the caret in the password box once the dialog is shown.
    pub fn focus_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.password_needs_focus) {
            gpui::Focusable::focus_handle(self.password_input.read(cx), cx).focus(window, cx);
        }
    }

    pub fn on_password_input(&mut self, _: &gpui::Entity<crate::text_input::TextInput>, ev: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            InputEvent::Submit(_) => self.submit_password(window, cx),
            InputEvent::Cancel => self.close_password(window, cx),
            _ => {}
        }
    }

    fn close_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.password_ask = None;
        self.password_input.update(cx, |i, cx| i.set_text("", None, cx));
        self.list_focus.focus(window, cx);
        cx.notify();
    }

    fn submit_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let password = self.password_input.read(cx).text().to_string();
        if password.is_empty() {
            return;
        }
        let what = self.password_ask.take();
        self.close_password(window, cx);
        match what {
            Some(PasswordFor::Job(mut run, label)) => {
                run.password = Some(password);
                run.restart();
                self.run_archive_job(run, label, cx);
            }
            Some(PasswordFor::Archive { file, dest, own_folder }) => self.extract_archive(file, dest, own_folder, Some(password), cx),
            None => {}
        }
    }

    pub fn render_password(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let what = self.password_ask.as_ref()?;
        let t = tokens(cx).clone();
        let head = if what.had_one() { ek_core::tr("Złe hasło. Spróbuj jeszcze raz", "Wrong password. Try again") } else { ek_core::tr("Podaj hasło", "Enter the password") };
        let body = div()
            .flex()
            .flex_col()
            .gap(t.spacing)
            .child(title(head, &t))
            .child(div().text_color(t.text_muted).child(ek_core::trf!("Archiwum „{}” jest chronione hasłem.", "The archive “{}” is protected with a password.", name_of(what.file()))))
            .child(div().p(t.sp_half()).rounded(t.radius).border_1().border_color(t.accent).child(self.password_input.clone()))
            .child(
                actions()
                    .child(button("pw-cancel", ek_core::tr("Anuluj", "Cancel"), Btn::Plain, &t).on_click(cx.listener(|ws, _, w, cx| ws.close_password(w, cx))))
                    .child(button("pw-ok", ek_core::tr("Wypakuj", "Extract"), Btn::Primary, &t).on_click(cx.listener(|ws, _, w, cx| ws.submit_password(w, cx)))),
            );
        Some(modal("password", 1, px(420.), &t, ek_core::trf!("{head}. Archiwum „{}” jest chronione hasłem.", "{head}. The archive “{}” is protected with a password.", name_of(what.file())), body))
    }

    // ---------- tidy folder ----------

    pub fn ask_tidy(&mut self, cx: &mut Context<Self>) {
        let dir = self.current_dir();
        if !real(&dir) || self.active_view().is_some_and(|v| v.loading) {
            return;
        }
        let entries = self.active_view().map(|v| v.all.clone()).unwrap_or_default();
        let plan = organize::plan(&entries);
        if plan.is_empty() {
            return self.warn(ek_core::tr("Nie ma czego sprzątać: brak luźnych plików znanych typów.", "Nothing to tidy up: no loose files of known types."), cx);
        }
        self.tidy = Some(Tidy { dir, plan });
        cx.notify();
    }

    fn run_tidy(&mut self, cx: &mut Context<Self>) {
        let Some(Tidy { dir, plan }) = self.tidy.take() else { return };
        let d = dir.clone();
        let task = cx.background_spawn(async move {
            // Folders that do not exist yet go away again on undo.
            let mut new: Vec<PathBuf> = plan.iter().map(|m| d.join(m.folder)).filter(|p| !p.exists()).collect();
            new.sort();
            new.dedup();
            let (done, errors) = organize::apply(&d, &plan);
            (done, errors, new)
        });
        self._bg.push(cx.spawn(async move |this, cx| {
            let (done, errors, new) = task.await;
            let _ = this.update(cx, |ws, cx| {
                // Undo runs from the end: files move back first, then the folders go.
                let steps = new
                    .into_iter()
                    .map(undo::Step::RemoveIfEmpty)
                    .chain(done.iter().map(|(old, new)| undo::Step::Move { now: new.clone(), before: old.clone() }))
                    .collect();
                let group = ws.new_group();
                let n = done.len();
                ws.undo.push(group, &ek_core::trf!("Porządkowanie: {n} {}", "Tidying up: {n} {}", elements(n)), steps);
                if !ws.labels.is_empty() {
                    for (from, to) in &done {
                        ws.labels.moved(from, to);
                    }
                    ws.labels_changed(cx);
                }
                for e in errors {
                    ws.warn(e, cx);
                }
                ws.sizes.invalidate(&dir);
                ws.reload_dir(&dir, cx);
            });
        }));
        cx.notify();
    }

    pub fn render_tidy(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tidy = self.tidy.as_ref()?;
        let t = tokens(cx).clone();
        let mut counts: std::collections::BTreeMap<&str, usize> = Default::default();
        for m in &tidy.plan {
            *counts.entry(m.folder).or_default() += 1;
        }
        let total = tidy.plan.len();
        let body = div()
            .flex()
            .flex_col()
            .gap(t.spacing)
            .child(title(ek_core::trf!("Posprzątać „{}”?", "Tidy up “{}”?", name_of(&tidy.dir)), &t))
            .child(div().text_color(t.text_muted).child(ek_core::tr("Luźne pliki trafią do podfolderów według typu. Nic nie zostanie nadpisane, a Ctrl+Z cofa całość.", "Loose files go into subfolders by type. Nothing is overwritten, and Ctrl+Z undoes it all.")))
            .children(counts.into_iter().map(|(folder, n)| {
                div()
                    .flex()
                    .justify_between()
                    .px(t.spacing)
                    .py(t.sp_half())
                    .rounded(t.radius)
                    .bg(t.hover)
                    .child(format!("{folder}\\"))
                    .child(format!("{n} {}", match (n, n % 10, n % 100) { (1, ..) => ek_core::tr("plik", "file"), (_, 2..=4, 12..=14) => ek_core::tr("plików", "files"), (_, 2..=4, _) => ek_core::tr("pliki", "files"), _ => ek_core::tr("plików", "files") }))
            }))
            .child(
                actions()
                    .child(button("tidy-cancel", ek_core::tr("Anuluj", "Cancel"), Btn::Plain, &t).on_click(cx.listener(|ws, _, _, cx| {
                        ws.tidy = None;
                        cx.notify()
                    })))
                    .child(button("tidy-ok", ek_core::trf!("Przenieś {total}", "Move {total}"), Btn::Primary, &t).on_click(cx.listener(|ws, _, _, cx| ws.run_tidy(cx)))),
            );
        Some(modal("tidy", 1, px(440.), &t, ek_core::trf!("Posprzątać „{}”?", "Tidy up “{}”?", name_of(&tidy.dir)), body))
    }

    // ---------- duplicates ----------

    fn in_duplicates(&self) -> bool {
        self.active_view().is_some_and(|v| matches!(Virtual::parse(&v.dir), Some(Virtual::Duplicates(_))))
    }

    /// The duplicate group ("Grupa N") each listed file belongs to.
    fn duplicate_groups(&self) -> std::collections::BTreeMap<String, Vec<std::sync::Arc<Path>>> {
        let mut groups: std::collections::BTreeMap<String, Vec<std::sync::Arc<Path>>> = Default::default();
        let Some(v) = self.active_view().filter(|_| self.in_duplicates()) else { return groups };
        for e in v.visible_entries() {
            if let Some(g) = v.notes.get(&e.path).and_then(|n| n.split(" · ").next()) {
                groups.entry(g.to_string()).or_default().push(e.path.clone());
            }
        }
        groups
    }

    /// Select every copy but one in each group (the one with the shortest path stays).
    pub fn select_spare_copies(&mut self, cx: &mut Context<Self>) {
        let spare: Vec<_> = self
            .duplicate_groups()
            .into_values()
            .flat_map(|mut g| {
                g.sort_by(|a, b| a.as_os_str().len().cmp(&b.as_os_str().len()).then_with(|| a.cmp(b)));
                g.into_iter().skip(1)
            })
            .collect();
        self.tabs.active_tab_mut().selection.set_paths(spare);
        cx.notify();
    }

    /// How many duplicate groups would lose every copy if `paths` were deleted.
    pub fn groups_wiped_out(&self, paths: &[PathBuf]) -> usize {
        self.duplicate_groups().values().filter(|g| g.iter().all(|f| paths.iter().any(|p| p.as_path() == &**f))).count()
    }
}
