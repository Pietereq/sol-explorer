//! Archives as folders (double click a .zip / .7z), extracting from them, and the
//! "find duplicates" / "compare folders" result lists.
use crate::workspace::Workspace;
use ek_core::virt::Virtual;
use ek_core::{CancelToken, Entry};
use gpui::Context;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Extraction jobs get ids far from the file-operation queue's.
static NEXT_EXTRACT_ID: AtomicU64 = AtomicU64::new(1 << 40);

/// What happens with the files an extraction wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    Nothing,
    /// Open the first one (double click inside an archive).
    Open,
    /// Put them on the clipboard (Ctrl+C inside an archive).
    Clipboard,
}

/// What an extraction (or packing) job needs to run, show progress, pause and retry.
#[derive(Clone)]
pub struct ExtractRun {
    pub file: PathBuf,
    pub inners: Vec<String>,
    /// The folder extracted into; the new ZIP when packing.
    pub dest: PathBuf,
    pub cancel: CancelToken,
    pub done: Arc<AtomicU64>,
    pub total: Arc<AtomicU64>,
    pub password: Option<String>,
    /// Not empty: pack these into `dest` instead of extracting.
    pub pack: Vec<PathBuf>,
    pub then: Then,
}

impl ExtractRun {
    pub fn new(file: PathBuf, inners: Vec<String>, dest: PathBuf, then: Then) -> Self {
        ExtractRun {
            file,
            inners,
            dest,
            cancel: CancelToken::new(),
            done: Arc::new(AtomicU64::new(0)),
            total: Arc::new(AtomicU64::new(0)),
            password: None,
            pack: Vec::new(),
            then,
        }
    }

    /// Fresh counters and cancel switch for running it again.
    pub fn restart(&mut self) {
        self.cancel = CancelToken::new();
        self.done = Arc::new(AtomicU64::new(0));
    }
}

/// Where files taken out of archives are put.
fn temp_root() -> PathBuf {
    std::env::temp_dir().join("Eksplorator").join("arch")
}

/// Delete what was taken out of archives more than a day ago.
pub fn clean_old_temp() {
    let Ok(dirs) = std::fs::read_dir(temp_root()) else { return };
    for d in dirs.flatten() {
        let old = d
            .metadata()
            .ok()
            .filter(|m| m.is_dir())
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > Duration::from_secs(24 * 3600));
        if old {
            let _ = std::fs::remove_dir_all(d.path());
        }
    }
}

/// Bytes of the files a packing job will read.
fn packed_size(p: &Path) -> u64 {
    let Ok(m) = std::fs::symlink_metadata(p) else { return 0 };
    if m.is_dir() {
        std::fs::read_dir(p).map(|rd| rd.flatten().map(|e| packed_size(&e.path())).sum()).unwrap_or(0)
    } else if m.is_file() {
        m.len()
    } else {
        0
    }
}
fn file_label(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// (archive, inside path) of an item listed inside an archive.
pub fn archive_item(p: &Path) -> Option<(PathBuf, String)> {
    match Virtual::parse(p)? {
        Virtual::Archive(f, inner) if !inner.is_empty() => Some((f, inner)),
        _ => None,
    }
}

/// A private temporary folder for files taken out of an archive (to open or copy).
fn temp_dir_for(archive: &Path) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    archive.hash(&mut h);
    std::time::SystemTime::now().hash(&mut h);
    temp_root().join(format!("{:x}", h.finish()))
}

impl Workspace {
    /// The archive the active tab is inside, if any.
    pub fn current_archive(&self) -> Option<PathBuf> {
        match Virtual::parse(&self.current_dir())? {
            Virtual::Archive(f, _) => Some(f),
            _ => None,
        }
    }

    /// Double click: archives open like folders, files inside them are extracted and opened.
    /// Returns `false` when the item is ordinary (the caller opens it).
    pub fn open_special(&mut self, e: &Entry, cx: &mut Context<Self>) -> bool {
        if !e.is_dir() && ek_core::archive::is_archive(&e.path) && !ek_core::virt::is_virtual(&e.path) {
            self.navigate(Virtual::Archive(e.path.to_path_buf(), String::new()).to_path(), cx);
            return true;
        }
        let Some((file, inner)) = archive_item(&e.path) else { return false };
        if e.is_dir() {
            return false; // a folder inside: plain navigation to its virtual path
        }
        let dest = temp_dir_for(&file);
        let label = ek_core::trf!("Otwieranie z „{}”", "Opening from “{}”", file_label(&file));
        self.run_archive_job(ExtractRun::new(file, vec![inner], dest, Then::Open), label, cx);
        true
    }

    /// Extract (or pack) as a job in the jobs panel: progress, pause, cancel, retry.
    pub fn run_archive_job(&mut self, run: ExtractRun, label: String, cx: &mut Context<Self>) {
        let id = NEXT_EXTRACT_ID.fetch_add(1, Ordering::Relaxed);
        self.job_list.push(crate::workspace::JobInfo {
            id,
            label: label.clone(),
            total: None,
            done: 0,
            current: file_label(&run.file),
            finished_at: None,
            error: None,
            op: ek_core::Op { kind: ek_core::OpKind::Copy, sources: vec![run.file.clone()], dest: Some(run.dest.clone()) },
            ops: Vec::new(),
            skipped: 0,
            issues: Vec::new(),
            started_at: Instant::now(),
            paused: false,
            lockers: Vec::new(),
            cancelled: false,
            extract: Some(run.clone()),
        });
        cx.notify();
        let work = {
            let run = run.clone();
            cx.background_spawn(async move {
                if !run.pack.is_empty() {
                    run.total.store(run.pack.iter().map(|p| packed_size(p)).sum(), Ordering::Relaxed);
                    ek_core::archive::create_zip(&run.pack, &run.dest, &run.cancel, &run.done)?;
                    return Ok(vec![run.dest.clone()]);
                }
                let password = run.password.as_deref();
                // Sizes first, for the progress bar (archives list quickly).
                if let Ok(items) = ek_core::archive::list_with(&run.file, 0, password) {
                    let total: u64 = items
                        .iter()
                        .filter(|i| run.inners.iter().any(|r| i.path == *r || i.path.starts_with(&format!("{r}/"))))
                        .map(|i| i.size)
                        .sum();
                    run.total.store(total, Ordering::Relaxed);
                }
                std::fs::create_dir_all(&run.dest)?;
                ek_core::archive::extract_with(&run.file, password, &run.inners, &run.dest, &run.cancel, &run.done)
            })
        };
        // Progress into the job row while it runs.
        let (done, total) = (run.done.clone(), run.total.clone());
        self._bg.push(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(200)).await;
                let alive = this.update(cx, |ws, cx| {
                    let Some(j) = ws.job_list.iter_mut().find(|j| j.id == id) else { return false };
                    if j.finished_at.is_some() {
                        return false;
                    }
                    j.done = done.load(Ordering::Relaxed);
                    j.total = Some(total.load(Ordering::Relaxed)).filter(|&t| t > 0);
                    cx.notify();
                    true
                });
                if !matches!(alive, Ok(true)) {
                    break;
                }
            }
        }));
        let reload: Vec<PathBuf> = [Some(run.dest.clone()), run.dest.parent().map(Path::to_path_buf)].into_iter().flatten().collect();
        self._bg.push(cx.spawn(async move |this, cx| {
            let res: std::io::Result<Vec<PathBuf>> = work.await;
            let _ = this.update(cx, |ws, cx| {
                let cancelled = run.cancel.is_cancelled();
                if let Some(j) = ws.job_list.iter_mut().find(|j| j.id == id) {
                    j.done = run.done.load(Ordering::Relaxed);
                    j.cancelled = cancelled;
                }
                match res {
                    Ok(out) => {
                        // Files in the temporary folder are not something to undo.
                        if !run.dest.starts_with(temp_root()) {
                            let group = ws.new_group();
                            let steps = out.iter().map(|p| ek_core::undo::Step::Recycle(p.clone())).collect();
                            ws.undo.push(group, &label, steps);
                        }
                        ws.finish_job(id, None, reload, Vec::new(), cx);
                        match run.then {
                            Then::Nothing => {}
                            Then::Open => {
                                if let Some(p) = out.first() {
                                    crate::workspace::open_bg(p.clone(), cx);
                                }
                            }
                            Then::Clipboard => {
                                if let Err(e) = ek_shell::clipboard_set_files(&out, false) {
                                    ws.warnings.push(e);
                                }
                            }
                        }
                    }
                    Err(e) if !cancelled && ek_core::archive::needs_password(&e.to_string()) => {
                        ws.job_list.retain(|j| j.id != id);
                        ws.ask_password(crate::tools::PasswordFor::Job(run, label), None, cx);
                    }
                    Err(e) => ws.finish_job(id, Some(if cancelled { ek_core::tr("Anulowano", "Cancelled").into() } else { e.to_string() }), reload, Vec::new(), cx),
                }
            });
        }));
    }

    /// Extract a whole archive into `dest` (see [`Workspace::extract_to`]).
    pub fn extract_archive(&mut self, a: PathBuf, dest: PathBuf, own_folder: Option<bool>, password: Option<String>, cx: &mut Context<Self>) {
        // Listing reads the archive: off the UI thread.
        let task = {
            let (a, password) = (a.clone(), password.clone());
            cx.background_spawn(async move { ek_core::archive::list_with(&a, 0, password.as_deref()) })
        };
        self._bg.push(cx.spawn(async move |this, cx| {
            let listed = task.await;
            let _ = this.update(cx, |ws, cx| {
                let items = match listed {
                    Ok(items) => items,
                    Err(e) if ek_core::archive::needs_password(&e.to_string()) => {
                        ws.ask_password(crate::tools::PasswordFor::Archive { file: a, dest, own_folder }, None, cx);
                        return;
                    }
                    Err(e) => return ws.warn(ek_core::trf!("Nie można otworzyć „{}”: {e}", "Cannot open “{}”: {e}", file_label(&a)), cx),
                };
                let top = ek_core::archive::whole(&items);
                let wrap = own_folder.unwrap_or_else(|| {
                    // One item inside, and nothing of that name here yet: straight in.
                    ek_core::archive::needs_own_folder(&items) || top.first().is_some_and(|t| dest.join(t).exists())
                });
                let target = if wrap { dest.join(ek_core::unique_name(&dest, &ek_core::archive::stem_name(&a))) } else { dest };
                let label = ek_core::trf!("Wypakowywanie „{}”", "Extracting “{}”", file_label(&a));
                let mut run = ExtractRun::new(a, top, target, Then::Nothing);
                run.password = password;
                ws.run_archive_job(run, label, cx);
            });
        }));
    }
    /// Selected items inside the archive the tab shows: (archive, inside paths).
    fn selected_in_archive(&self) -> Option<(PathBuf, Vec<String>)> {
        let mut file = None;
        let mut inners = Vec::new();
        for p in self.selected_paths() {
            let (f, i) = archive_item(&p)?;
            file = Some(f);
            inners.push(i);
        }
        Some((file?, inners))
    }

    /// Ctrl+C inside an archive: take the items out to a temporary folder and copy those.
    pub fn copy_from_archive(&mut self, cx: &mut Context<Self>) -> bool {
        if self.current_archive().is_none() {
            return false;
        }
        let Some((file, inners)) = self.selected_in_archive() else { return true };
        let label = ek_core::trf!("Kopiowanie z „{}”", "Copying from “{}”", file_label(&file));
        let dest = temp_dir_for(&file);
        self.run_archive_job(ExtractRun::new(file, inners, dest, Then::Clipboard), label, cx);
        true
    }
    /// Extract the selection inside an archive, or the selected archives, into `dest`.
    /// Whole archives: `own_folder` true puts each into a folder named after it,
    /// `None` decides per archive (one item inside goes straight in, see "Wypakuj tutaj").
    pub fn extract_to(&mut self, dest: PathBuf, own_folder: Option<bool>, cx: &mut Context<Self>) {
        if let Some((file, inners)) = self.selected_in_archive() {
            let label = ek_core::trf!("Wypakowywanie z „{}”", "Extracting from “{}”", file_label(&file));
            self.run_archive_job(ExtractRun::new(file, inners, dest, Then::Nothing), label, cx);
            return;
        }
        for a in self.selected_paths().into_iter().filter(|p| ek_core::archive::is_archive(p) && p.is_file()) {
            self.extract_archive(a, dest.clone(), own_folder, None, cx);
        }
        cx.notify();
    }
    /// "Wypakuj do…": ask for a folder (Windows dialog), then extract there.
    pub fn extract_pick(&mut self, cx: &mut Context<Self>) {
        let start = Some(self.current_dir()).filter(|d| !d.as_os_str().is_empty() && !ek_core::virt::is_virtual(d));
        let task = cx.background_spawn(async move { ek_shell::pick::pick_folder(ek_core::tr("Wypakuj do folderu", "Extract to folder"), start.as_deref()) });
        self._bg.push(cx.spawn(async move |this, cx| {
            if let Some(dest) = task.await {
                let _ = this.update(cx, |ws, cx| ws.extract_to(dest, None, cx));
            }
        }));
    }

    /// "Wypakuj tutaj": next to the archive (in its folder).
    pub fn extract_here(&mut self, own_folder: Option<bool>, cx: &mut Context<Self>) {
        let dest = match self.current_archive() {
            Some(f) => f.parent().map(Path::to_path_buf),
            None => Some(self.current_dir()),
        };
        if let Some(d) = dest.filter(|d| !d.as_os_str().is_empty() && !ek_core::virt::is_virtual(d)) {
            self.extract_to(d, own_folder, cx);
        }
    }

    pub fn find_duplicates_in(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        if dir.as_os_str().is_empty() || ek_core::virt::is_virtual(&dir) {
            return;
        }
        let path = Virtual::Duplicates(dir).to_path();
        self.open_tab(path, cx);
        // Copies of one file have one size: biggest first keeps them together.
        let t = self.tabs.active_tab_mut();
        t.sort.key = ek_core::SortKey::Size;
        t.sort.ascending = false;
        let id = self.active_id();
        self.recompute(id, cx);
    }

    pub fn compare_folders(&mut self, left: PathBuf, right: PathBuf, cx: &mut Context<Self>) {
        let ok = |p: &Path| !p.as_os_str().is_empty() && !ek_core::virt::is_virtual(p);
        if ok(&left) && ok(&right) && left != right {
            self.open_tab(Virtual::Compare(left, right).to_path(), cx);
        }
    }

    /// Two panes: compare their folders.
    pub fn compare_panes(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.dual else {
            self.warnings.push(ek_core::tr("Włącz dwa panele (Ctrl+Shift+D), żeby porównać ich foldery.", "Turn on two panes (Ctrl+Shift+D) to compare their folders.").into());
            cx.notify();
            return;
        };
        let dir_of = |ws: &Workspace, id: u64| ws.tabs.tabs.iter().find(|t| t.id == id).map(|t| t.history.current().to_path_buf());
        if let (Some(l), Some(r)) = (dir_of(self, d.left), dir_of(self, d.right)) {
            self.compare_folders(l, r, cx);
        }
    }

    /// Text for the location column of result lists: the item's note, else its folder.
    pub fn result_note(&self, e: &Entry) -> String {
        if let Some(n) = self.active_view().and_then(|v| v.notes.get(&e.path)) {
            return n.clone();
        }
        if let Some((file, inner)) = archive_item(&e.path) {
            let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            return match inner.rsplit_once('/') {
                Some((dir, _)) => format!("{name}/{dir}"),
                None => name,
            };
        }
        let parent = e.path.parent().unwrap_or(Path::new(""));
        // Search box hits below the open folder: where inside it.
        if let Some(v) = self.active_view().filter(|v| !v.deep.is_empty()) {
            return deep_note(&v.dir, parent);
        }
        parent.to_string_lossy().into_owned()
    }
}

/// Location of a search box hit relative to the open folder ("Ten folder" for its own items).
pub fn deep_note(dir: &Path, parent: &Path) -> String {
    match parent.strip_prefix(dir) {
        Ok(rel) if rel.as_os_str().is_empty() => ek_core::tr("Ten folder", "This folder").into(),
        Ok(rel) => rel.to_string_lossy().into_owned(),
        Err(_) => parent.to_string_lossy().into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deep_note_is_relative_to_the_open_folder() {
        let d = Path::new("/home/u/docs");
        assert_eq!(deep_note(d, d), "Ten folder");
        assert_eq!(deep_note(d, &d.join("a").join("b")), Path::new("a").join("b").to_string_lossy());
        assert_eq!(deep_note(d, Path::new("/tmp")), "/tmp");
    }

    #[test]
    fn deep_search_starts_at_two_letters() {
        assert!(!crate::workspace::deep_worth_it(" a "));
        assert!(crate::workspace::deep_worth_it("ab"));
    }

    #[test]
    fn items_inside_archives_are_recognised() {
        let zip = std::env::temp_dir().join("a.zip");
        let p = Virtual::Archive(zip.clone(), "docs/x.txt".into()).to_path();
        assert_eq!(archive_item(&p), Some((zip.clone(), "docs/x.txt".into())));
        assert_eq!(archive_item(&Virtual::Archive(zip, String::new()).to_path()), None, "the archive's top is not an item");
        assert_eq!(archive_item(Path::new("/tmp/x.txt")), None);
    }
}

// ---------- context menu entries ----------

use crate::a11y::Accessible;
use crate::theme::Tokens;
use gpui::{AnyElement, SharedString, div, prelude::*, px};

fn menu_item(id: &'static str, label: impl Into<SharedString>, t: &Tokens) -> gpui::Stateful<gpui::Div> {
    let label = label.into();
    div()
        .id(id)
        .control(gpui::Role::MenuItem, label.clone(), t)
        .px(t.spacing)
        .h(t.row_height)
        .flex()
        .items_center()
        .rounded(t.radius / 1.5)
        .cursor_pointer()
        .hover(|s| s.bg(t.hover))
        .child(label)
}

impl Workspace {
    /// Extract / duplicates / compare entries for the item menu (empty when none apply).
    pub fn render_tool_items(&self, paths: &[PathBuf], t: &Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out: Vec<AnyElement> = Vec::new();
        let in_archive = self.current_archive().is_some();
        let archives = !in_archive && paths.iter().any(|p| ek_core::archive::is_archive(p) && p.is_file());
        if in_archive || archives {
            let n_arch = paths.iter().filter(|p| ek_core::archive::is_archive(p)).count();
            out.push(
                menu_item("m-extract-here", if in_archive { ek_core::tr("Wypakuj obok archiwum", "Extract next to the archive") } else { ek_core::tr("Wypakuj tutaj", "Extract here") }, t)
                    .on_click(cx.listener(|ws, _, _, cx| {
                        ws.menu = None;
                        ws.extract_here(None, cx);
                    }))
                    .into_any_element(),
            );
            if archives {
                let label = match paths.iter().find(|p| ek_core::archive::is_archive(p)) {
                    Some(a) if n_arch == 1 => ek_core::trf!("Wypakuj do „{}\\”", "Extract to “{}\\”", ek_core::archive::stem_name(a)),
                    _ => ek_core::tr("Wypakuj każde do osobnego folderu", "Extract each to its own folder").into(),
                };
                out.push(
                    menu_item("m-extract-folder", label, t)
                        .on_click(cx.listener(|ws, _, _, cx| {
                            ws.menu = None;
                            ws.extract_here(Some(true), cx);
                        }))
                        .into_any_element(),
                );
            }
            if let Some(dest) = self.other_pane_dir() {
                out.push(
                    menu_item("m-extract-other", ek_core::tr("Wypakuj do drugiego panelu", "Extract to the other pane"), t)
                        .on_click(cx.listener(move |ws, _, _, cx| {
                            ws.menu = None;
                            ws.extract_to(dest.clone(), None, cx);
                        }))
                        .into_any_element(),
                );
            }
            if cfg!(windows) {
                out.push(
                    menu_item("m-extract-pick", ek_core::tr("Wypakuj do…", "Extract to…"), t)
                        .on_click(cx.listener(|ws, _, _, cx| {
                            ws.menu = None;
                            ws.extract_pick(cx);
                        }))
                        .into_any_element(),
                );
            }
        }
        let dirs: Vec<PathBuf> = if in_archive { Vec::new() } else { paths.iter().filter(|p| !ek_core::virt::is_virtual(p) && p.is_dir()).cloned().collect() };
        if dirs.len() == 1 && paths.len() == 1 {
            let d = dirs[0].clone();
            out.push(
                menu_item("m-dupes", ek_core::tr("Znajdź duplikaty w folderze", "Find duplicates in folder"), t)
                    .on_click(cx.listener(move |ws, _, _, cx| {
                        ws.menu = None;
                        ws.find_duplicates_in(d.clone(), cx);
                    }))
                    .into_any_element(),
            );
        }
        if dirs.len() == 2 && paths.len() == 2 {
            let (a, b) = (dirs[0].clone(), dirs[1].clone());
            out.push(
                menu_item("m-compare", ek_core::tr("Porównaj te foldery", "Compare these folders"), t)
                    .on_click(cx.listener(move |ws, _, _, cx| {
                        ws.menu = None;
                        ws.compare_folders(a.clone(), b.clone(), cx);
                    }))
                    .into_any_element(),
            );
        }
        if !in_archive && !paths.is_empty() && !self.in_results() {
            let p = paths.to_vec();
            out.push(
                menu_item("m-zip", ek_core::tr("Spakuj do ZIP", "Compress to ZIP"), t)
                    .on_click(cx.listener(move |ws, _, _, cx| {
                        ws.menu = None;
                        ws.pack_zip(p.clone(), cx);
                    }))
                    .into_any_element(),
            );
        }
        if dirs.len() == 1 && paths.len() == 1 {
            let d = dirs[0].clone();
            out.push(
                menu_item("m-map", ek_core::tr("Mapa rozmiarów", "Size map"), t)
                    .on_click(cx.listener(move |ws, _, _, cx| {
                        ws.menu = None;
                        ws.open_disk_map(d.clone(), cx);
                    }))
                    .into_any_element(),
            );
        }
        if matches!(self.active_view().and_then(|v| Virtual::parse(&v.dir)), Some(Virtual::Duplicates(_))) {
            out.push(
                menu_item("m-spare", ek_core::tr("Zaznacz kopie (zostaw po jednej)", "Select copies (keep one of each)"), t)
                    .on_click(cx.listener(|ws, _, _, cx| {
                        ws.menu = None;
                        ws.select_spare_copies(cx);
                    }))
                    .into_any_element(),
            );
        }
        if !out.is_empty() {
            out.insert(0, div().my(px(3.)).h(px(1.)).bg(t.border).into_any_element());
        }
        out
    }
}
