//! Root view: owns settings, tabs, folder views, the size engine and the job queue.
use crate::actions::*;
use crate::folder::{FolderView, drive_entries};
use crate::platform;
use crate::text_input::{InputEvent, TextInput};
use crate::theme::{Raised, tokens};
use ek_core::settings::{self, Settings, Theme};
use ek_core::{
    CancelToken, DriveKind, Entry, JobEvent, JobQueue, ListEvent, Op, OpKind, Priority,
    RecentList, SizeEngine, SizePolicy, SizeState, Tabs, list_dir, unique_name, validate_name,
    visible_indices,
};
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{
    App, Context, Entity, FocusHandle, Focusable, KeyDownEvent, MouseButton, NavigationDirection, Pixels, Point,
    Subscription, Task, Window, div, prelude::*,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Everything loaded before the window opens.
pub struct Startup {
    pub settings: Settings,
    pub themes: Vec<Theme>,
    pub warnings: Vec<String>,
    pub dir: PathBuf,
    /// What to open first (command line).
    pub start: crate::cli::StartTarget,
}

impl Startup {
    pub fn load() -> Self {
        let dir = platform::settings_dir();
        let (mut settings, themes, warnings) = settings::load(&dir);
        if settings.favorites.is_empty() {
            settings.favorites = platform::known_folders();
        }
        Startup { settings, themes, warnings, dir, start: Default::default() }
    }


}

pub struct JobInfo {
    pub id: u64,
    pub label: String,
    pub total: Option<u64>,
    pub done: u64,
    pub current: String,
    pub finished_at: Option<Instant>,
    pub error: Option<String>,
    /// The operation, kept so a failed job can be retried.
    pub op: Op,
    pub started_at: Instant,
    pub paused: bool,
    /// Programs holding the files open (looked up after a failure).
    pub lockers: Vec<ek_shell::locks::Locker>,
    pub cancelled: bool,
    /// Set for archive extraction (runs outside the file-operation queue).
    pub extract: Option<crate::archive_ui::ExtractRun>,
}

/// A dialog of another program waiting for our choice.
#[derive(Clone, Debug)]
pub struct PickRequest {
    pub hwnd: isize,
    pub title: String,
}

/// Names already taken at the destination: asked once for all of them.
pub struct ConflictAsk {
    pub op: Op,
    pub label: String,
    pub plan: ek_core::conflict::Plan,
    /// One slot per clash; `None` until answered.
    pub answers: Vec<Option<ek_core::conflict::Resolution>>,
    /// The clash being asked about.
    pub cursor: usize,
    /// "Do this for all remaining" checkbox.
    pub apply_all: bool,
}

/// Which way a mouse button moves through history: `Some(true)` back, `Some(false)`
/// forward, `None` for buttons that don't navigate.
pub fn mouse_history(b: MouseButton) -> Option<bool> {
    match b {
        MouseButton::Navigate(NavigationDirection::Back) => Some(true),
        MouseButton::Navigate(NavigationDirection::Forward) => Some(false),
        _ => None,
    }
}

/// How long a finished job's summary stays on screen.
pub const JOB_SUMMARY_FOR: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictChoice {
    Replace,
    Skip,
    KeepBoth,
    /// Replace when the incoming item is newer, else skip.
    IfNewer,
    Cancel,
}

pub struct Confirm {
    pub text: String,
    pub op: Op,
}

pub struct ContextMenu {
    pub position: Point<Pixels>,
    pub paths: Vec<PathBuf>,
}

pub struct Workspace {
    pub focus: FocusHandle,
    pub list_focus: FocusHandle,
    pub settings: Settings,
    pub themes: Vec<Theme>,
    pub settings_dir: PathBuf,
    pub warnings: Vec<String>,
    pub tabs: Tabs,
    pub views: HashMap<u64, FolderView>,
    pub sizes: Arc<SizeEngine>,
    pub policy: SizePolicy,
    drive_kinds: HashMap<PathBuf, DriveKind>,
    pub jobs: JobQueue,
    pub job_list: Vec<JobInfo>,
    pub recent: RecentList,
    pub drives: Vec<platform::Drive>,
    pub path_input: Entity<TextInput>,
    pub filter_input: Entity<TextInput>,
    pub rename_input: Entity<TextInput>,
    pub path_editing: bool,
    pub renaming: Option<Arc<Path>>,
    pub rename_error: Option<String>,
    pending_rename: Option<PathBuf>,
    /// (tab, item) to select once that tab's listing is done (command line `file` / `/select,`).
    pending_select: Option<(u64, PathBuf)>,
    pub confirm: Option<Confirm>,
    pub conflict: Option<ConflictAsk>,
    /// Set while Sol Explorer is choosing a file for another program's dialog.
    pub pick: Option<PickRequest>,
    pub batch: Option<crate::batch_rename::BatchRename>,
    /// Colour tags on files and folders (`labels.toml`).
    pub labels: ek_core::labels::Labels,
    /// Search window (Ctrl+Shift+F, see `search_ui.rs`).
    pub search: Option<crate::search_ui::SearchPalette>,
    /// Cut items waiting to be pasted (drawn faded).
    pub cut: ek_core::cut::CutMarks,
    /// Two panes side by side (see `dual.rs`).
    pub dual: Option<ek_core::dual::DualPanes>,
    pub menu: Option<ContextMenu>,
    pub dropdown: Option<crate::commandbar::Dropdown>,
    pub system_dark: bool,
    applied_backdrop: Option<ek_core::settings::Backdrop>,
    pub drag_origin: Option<(Point<Pixels>, Arc<Path>)>,
    /// The settings page, shown instead of the toolbar and file list while open.
    pub settings_page: Option<Entity<crate::settings_view::SettingsPage>>,
    /// Edits made on the settings page that the debounced save hasn't written yet.
    /// While set, the file watcher doesn't reload settings (it would undo those edits).
    pub settings_dirty: bool,
    /// User themes edited on the settings page and not yet written.
    pub dirty_themes: Vec<String>,
    type_buffer: (String, Instant),
    /// View levels, grouping, zoom (see `views.rs`).
    pub vs: crate::views::ViewState,
    /// Rubber-band selection and recorded item bounds (see `marquee.rs`).
    pub mq: crate::marquee::MarqueeState,
    /// Details / preview pane state (see `pane.rs`).
    pub pane: crate::pane::PaneState,
    _subs: Vec<Subscription>,
    pub(crate) _bg: Vec<Task<()>>,
    /// Sidebar folder tree and the folders it is listing right now.
    pub tree: ek_core::tree::FolderTree,
    pub tree_loading: std::collections::HashSet<PathBuf>,
    /// Ctrl+Z history.
    pub undo: ek_core::undo::Stack,
    pub undoing: bool,
    /// Jobs that belong to one user action are undone together.
    job_groups: HashMap<u64, u64>,
    group_now: Option<u64>,
    last_group: u64,
    pub saved_session: ek_core::session::Session,
    pub password_ask: Option<crate::tools::PasswordFor>,
    pub password_input: Entity<TextInput>,
    pub password_needs_focus: bool,
    pub tidy: Option<crate::tools::Tidy>,
    pub disk_map: Option<crate::diskmap::DiskMap>,
    /// When closing was last refused because files were still being worked on.
    close_warned: Option<Instant>,
}

impl Workspace {
    pub fn new(st: Startup, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 8);
        let sizes = Arc::new(SizeEngine::new(threads));
        let cache = st.dir.join("sizes-cache.json");
        {
            let sizes = sizes.clone();
            std::thread::spawn(move || sizes.load_cache(&cache));
        }
        let jobs = JobQueue::new(Arc::new(ek_shell::ShellBackend));
        let path_input = cx.new(|cx| TextInput::new("Wpisz ścieżkę…", cx));
        let filter_input = cx.new(|cx| TextInput::new("Szukaj", cx));
        let rename_input = cx.new(|cx| TextInput::new("", cx));
        let password_input = cx.new(|cx| TextInput::new("Hasło", cx).masked());
        let subs = vec![
            cx.subscribe_in(&password_input, window, Self::on_password_input),
            cx.on_app_quit(|ws: &mut Workspace, _| {
                ws.save_size_cache();
                if ws.settings_dirty || !ws.dirty_themes.is_empty() {
                    ws.persist_settings();
                }
                async {}
            }),
            cx.subscribe_in(&path_input, window, Self::on_path_input),
            cx.subscribe_in(&filter_input, window, Self::on_filter_input),
            cx.subscribe_in(&rename_input, window, Self::on_rename_input),
        ];
        // Started without a folder: bring the last tabs back.
        let session = (st.settings.restore_tabs && matches!(st.start, crate::cli::StartTarget::Default))
            .then(|| ek_core::session::Session::load(&st.dir))
            .flatten();
        let (start, select) = st.start.folder_and_selection(&platform::home_dir());
        let start = session.as_ref().map_or(start, |s| s.tabs[0].clone());
        let mut ws = Workspace {
            focus: cx.focus_handle(),
            list_focus: cx.focus_handle(),
            policy: policy_from(&st.settings),
            settings: st.settings,
            themes: st.themes,
            dual: None,
            cut: Default::default(),
            search: None,
            labels: ek_core::labels::Labels::load(&st.dir.join("labels.toml")),
            settings_dir: st.dir,
            warnings: st.warnings,
            tabs: Tabs::new(start.clone()),
            views: HashMap::new(),
            sizes,
            drive_kinds: HashMap::new(),
            jobs,
            job_list: Vec::new(),
            recent: RecentList::new(),
            drives: Vec::new(),
            path_input,
            filter_input,
            rename_input,
            path_editing: false,
            renaming: None,
            rename_error: None,
            pending_rename: None,
            pending_select: None,
            confirm: None,
            conflict: None,
            pick: None,
            batch: None,
            menu: None,
            dropdown: None,
            system_dark: crate::theme::is_dark(window.appearance()),
            applied_backdrop: None,
            drag_origin: None,
            settings_page: None,
            settings_dirty: false,
            dirty_themes: Vec::new(),
            type_buffer: (String::new(), Instant::now()),
            vs: Default::default(),
            mq: Default::default(),
            pane: Default::default(),
            _subs: subs,
            _bg: Vec::new(),
            tree: Default::default(),
            tree_loading: Default::default(),
            undo: Default::default(),
            undoing: false,
            job_groups: HashMap::new(),
            group_now: None,
            last_group: 0,
            saved_session: Default::default(),
            password_ask: None,
            password_input,
            password_needs_focus: false,
            tidy: None,
            disk_map: None,
            close_warned: None,
        };
        let id = ws.tabs.active_tab().id;
        ws.pending_select = select.map(|p| (id, p));
        ws.load(id, start, cx);
        if let Some(s) = session {
            for p in s.tabs.iter().skip(1) {
                ws.tabs.open(p.clone());
            }
            if let Some(active) = ws.tabs.tabs.get(s.active).map(|t| t.id) {
                ws.activate_tab(active, cx);
            }
        }
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| this.update(cx, |ws, cx| ws.may_close(cx)).unwrap_or(true));
        ws.refresh_drives(cx);
        ws.listen_sizes(cx);
        ws.listen_jobs(cx);
        ws.watch_settings(cx);
        // New version on GitHub: at start, then the check repeats once a day.
        ws.auto_check_updates(cx);
        ws._bg.push(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(std::time::Duration::from_secs(3600)).await;
            if this.update(cx, |ws, cx| ws.auto_check_updates(cx)).is_err() {
                break;
            }
        }));
        ws.list_focus.focus(window, cx);
        ws._subs.push(cx.observe_window_appearance(window, |ws, window, cx| {
            // Windows switched light/dark: matters for "jak w systemie" mode.
            ws.system_dark = crate::theme::is_dark(window.appearance());
            ws.apply_settings(cx);
        }));
        ws
    }

    // ---------- tabs & navigation ----------

    pub fn active_id(&self) -> u64 {
        self.tabs.active_tab().id
    }

    /// Select `path` in tab `tab` once its listing is done.
    pub fn set_pending_select(&mut self, tab: u64, path: PathBuf) {
        self.pending_select = Some((tab, path));
    }

    /// Run `f` as if tab `id` were active (lazy list rows of the pane without focus).
    pub fn with_tab<R>(&mut self, id: u64, f: impl FnOnce(&mut Self) -> R) -> R {
        let saved = self.tabs.active;
        if let Some(i) = self.tabs.tabs.iter().position(|t| t.id == id) {
            self.tabs.active = i;
        }
        let r = f(self);
        // The tab list may have changed inside `f` only through user actions, never here.
        self.tabs.active = saved.min(self.tabs.tabs.len().saturating_sub(1));
        r
    }

    pub fn active_view(&self) -> Option<&FolderView> {
        self.views.get(&self.active_id())
    }

    /// The active tab shows a result list (tag, search, duplicates…), not a real folder.
    pub fn in_results(&self) -> bool {
        self.active_view().is_some_and(|v| ek_core::virt::is_virtual(&v.dir) || !v.deep.is_empty())
    }

    pub fn current_dir(&self) -> PathBuf {
        self.tabs.active_tab().history.current().to_path_buf()
    }

    /// Navigate the active tab to `path` (empty path = "Ten komputer").
    pub fn navigate(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let id = self.active_id();
        if !path.as_os_str().is_empty() && !ek_core::virt::is_virtual(&path) {
            self.recent.push(path.clone());
        }
        let tab = self.tabs.active_tab_mut();
        tab.history.navigate(path.clone());
        tab.selection.clear();
        tab.filter.clear();
        self.filter_input.update(cx, |i, cx| i.set_text("", None, cx));
        self.path_editing = false;
        self.renaming = None;
        self.load(id, path, cx);
    }

    pub fn open_tab(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let id = self.tabs.open(path.clone());
        self.load(id, path, cx);
        cx.notify();
    }

    /// Opens what another launch asked for (single instance) in a new tab.
    pub fn open_target(&mut self, target: &crate::cli::StartTarget, cx: &mut Context<Self>) {
        if let crate::cli::StartTarget::Pick { hwnd, title } = target {
            self.begin_pick(*hwnd, title.clone(), cx);
            return;
        }
        let (dir, select) = target.folder_and_selection(&platform::home_dir());
        if !dir.as_os_str().is_empty() {
            self.recent.push(dir.clone());
        }
        let id = self.tabs.open(dir.clone());
        self.pending_select = select.map(|p| (id, p));
        self.load(id, dir, cx);
        cx.notify();
    }

    /// Selects `p` in tab `tab_id` and scrolls to it (if listed).
    fn select_path(&mut self, tab_id: u64, p: &Path, cx: &mut Context<Self>) {
        let Some(view) = self.views.get(&tab_id) else { return };
        let Some(ix) = view.position_of(p) else { return };
        let Some(e) = view.entry(ix) else { return };
        let path = e.path.clone();
        view.scroll.scroll_to_item(ix, gpui::ScrollStrategy::Nearest);
        if let Some(tab) = self.tabs.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.selection.select_only(path);
        }
        cx.notify();
    }

    pub fn close_tab(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.tabs.tabs.len() <= 1 {
            return;
        }
        self.tabs.close(id);
        self.views.remove(&id);
        cx.notify();
    }

    /// Toggle a colour tag on every given item (all get it, unless all already have it).
    pub fn toggle_tag(&mut self, paths: &[PathBuf], c: ek_core::labels::TagColor, cx: &mut Context<Self>) {
        let all_have = paths.iter().all(|p| self.labels.tags(p).contains(&c));
        for p in paths {
            if all_have || !self.labels.tags(p).contains(&c) {
                self.labels.toggle(p, c);
            }
        }
        self.labels_changed(cx);
    }

    pub fn clear_tags(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        for p in paths {
            self.labels.clear(p);
        }
        self.labels_changed(cx);
    }

    pub fn labels_changed(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = self.labels.save(&self.settings_dir.join("labels.toml")) {
            self.warnings.push(format!("Nie udało się zapisać tagów: {e}"));
        }
        // Tag lists that are open show the change right away.
        let open: Vec<PathBuf> = self.views.values().map(|v| v.dir.clone()).filter(|d| matches!(ek_core::virt::Virtual::parse(d), Some(ek_core::virt::Virtual::Tag(_)))).collect();
        for d in open {
            self.reload_dir(&d, cx);
        }
        cx.notify();
    }

    pub fn reopen_tab(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.tabs.reopen_closed() {
            self.activate_tab(id, cx);
        }
    }

    pub fn duplicate_tab(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(new) = self.tabs.duplicate(id) {
            self.activate_tab(new, cx);
        }
    }

    pub fn close_other_tabs(&mut self, id: u64, cx: &mut Context<Self>) {
        let others: Vec<u64> = self.tabs.tabs.iter().map(|t| t.id).filter(|&t| t != id).collect();
        self.tabs.close_others(id);
        for o in others {
            self.views.remove(&o);
        }
        self.activate_tab(id, cx);
    }

    /// Move a tab into a window of its own (the last tab is copied instead).
    pub fn tab_to_window(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(dir) = self.tabs.tabs.iter().find(|t| t.id == id).map(|t| t.history.current().to_path_buf()) else { return };
        if self.tabs.detach(id).is_some() {
            self.views.remove(&id);
            let active = self.active_id();
            self.activate_tab(active, cx);
        }
        let target = if dir.as_os_str().is_empty() { crate::cli::StartTarget::ThisPc } else { crate::cli::StartTarget::Folder(dir) };
        crate::open_main_window(cx, target).detach();
    }

    pub fn activate_tab(&mut self, id: u64, cx: &mut Context<Self>) {
        self.tabs.activate(id);
        if !self.views.contains_key(&id) {
            let p = self.current_dir();
            self.load(id, p, cx);
        }
        self.renaming = None;
        cx.notify();
    }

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
    fn start_listing(&mut self, tab_id: u64, dir: PathBuf, refresh: bool, cx: &mut Context<Self>) {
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

    fn apply_list(&mut self, tab_id: u64, events: Vec<ListEvent>, cx: &mut Context<Self>) {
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

    fn listen_sizes(&mut self, cx: &mut Context<Self>) {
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
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        }));
    }

    fn drive_kind(&mut self, p: &Path) -> DriveKind {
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

    // ---------- choosing for another program's dialog ----------

    pub fn begin_pick(&mut self, hwnd: isize, title: String, cx: &mut Context<Self>) {
        self.pick = Some(PickRequest { hwnd, title });
        cx.notify();
    }

    pub fn cancel_pick(&mut self, cx: &mut Context<Self>) {
        self.pick = None;
        cx.notify();
    }

    /// Sends the choice to the waiting dialog (on a background thread: the dialog's
    /// program may be slow to answer) and leaves choose mode.
    pub fn finish_pick(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(req) = self.pick.take() else { return };
        cx.notify();
        let Some(fill) = ek_shell::dialog_bridge::plan_fill(&paths) else {
            self.pick = Some(req);
            return;
        };
        let hwnd = req.hwnd;
        std::thread::spawn(move || {
            if let Err(e) = ek_shell::dialog_bridge::fill(hwnd, &fill) {
                eprintln!("Sol Explorer: {e}");
            }
        });
    }

    /// "Wybierz zaznaczone": the selection, or the open folder when nothing is selected.
    pub fn pick_selected(&mut self, cx: &mut Context<Self>) {
        let mut paths = self.selected_paths();
        if paths.is_empty() {
            paths.push(self.current_dir());
        }
        self.finish_pick(paths, cx);
    }

    pub fn pick_this_folder(&mut self, cx: &mut Context<Self>) {
        let dir = self.current_dir();
        self.finish_pick(vec![dir], cx);
    }

    // ---------- selection helpers ----------

    pub fn selected_paths(&self) -> Vec<PathBuf> {
        self.tabs.active_tab().selection.paths().iter().map(|p| p.to_path_buf()).collect()
    }

    pub fn click_entry(&mut self, path: Arc<Path>, ctrl: bool, shift: bool, cx: &mut Context<Self>) {
        let entries = if shift { self.active_view().map(|v| v.display_entries()) } else { None };
        let sel = &mut self.tabs.active_tab_mut().selection;
        if ctrl {
            sel.toggle(path);
        } else if shift {
            sel.extend_to(entries.as_deref().unwrap_or(&[]), &path);
        } else {
            sel.select_only(path);
        }
        self.menu = None;
        cx.notify();
    }

    pub fn open_entry(&mut self, e: &Entry, cx: &mut Context<Self>) {
        if self.open_special(e, cx) {
            return;
        }
        if self.pick.is_some() && !e.is_dir() {
            self.finish_pick(vec![e.path.to_path_buf()], cx);
            return;
        }
        if e.is_dir() {
            self.navigate(e.path.to_path_buf(), cx);
        } else {
            open_bg(e.path.to_path_buf(), cx);
        }
    }

    fn move_cursor(&mut self, delta: isize, extend: bool, cx: &mut Context<Self>) {
        let Some(view) = self.active_view() else { return };
        // Display order: groups reorder entries and collapsed groups hide them.
        let order = view.display_positions();
        if order.is_empty() {
            return;
        }
        let sel = &self.tabs.active_tab().selection;
        let cur = sel
            .paths()
            .last()
            .and_then(|p| view.position_of(p))
            .and_then(|pos| order.iter().position(|&o| o == pos))
            .map(|i| i as isize)
            .unwrap_or(-1);
        let n = order.len() as isize;
        // Nothing selected yet: End goes to the last entry, any other step to the first.
        let next = if cur < 0 { if delta >= n { n - 1 } else { 0 } } else { (cur + delta).clamp(0, n - 1) } as usize;
        let pos = order[next];
        let Some(e) = view.entry(pos) else { return };
        let path = e.path.clone();
        self.scroll_to_pos(pos);
        self.click_entry(path, false, extend, cx);
    }

    // ---------- file operations ----------

    /// Start a file operation. Copies and moves whose names are taken at the
    /// destination ask first (once for all of them).
    pub fn submit(&mut self, op: Op, label: String) {
        if matches!(op.kind, OpKind::Copy | OpKind::Move) {
            if let Some(dest) = op.dest.as_deref() {
                let plan = ek_core::conflict::scan(&op.sources, dest, 50_000);
                if !plan.clashes.is_empty() {
                    let answers = vec![None; plan.clashes.len()];
                    self.conflict = Some(ConflictAsk { op, label, plan, answers, cursor: 0, apply_all: false });
                    return;
                }
                if plan.has_merges() {
                    // Folders meeting folders merge, like Windows does; nothing to ask.
                    self.submit_plan(&op, &label, &plan, &[]);
                    return;
                }
            }
        }
        self.submit_now(op, label);
    }

    pub fn new_group(&mut self) -> u64 {
        self.last_group += 1;
        self.last_group
    }

    fn submit_plan(&mut self, op: &Op, label: &str, plan: &ek_core::conflict::Plan, answers: &[ek_core::conflict::Resolution]) {
        let ops = ek_core::conflict::expand(&op.kind, plan, answers);
        self.group_now = Some(self.new_group());
        for (i, o) in ops.into_iter().enumerate() {
            let l = match o.kind {
                OpKind::Recycle => {
                    let n = o.sources.len();
                    format!("Do Kosza: {n} {}", elements(n))
                }
                OpKind::RemoveEmptyDirs => format!("Porządkowanie: {label}"),
                _ if i == 0 => label.to_string(),
                _ => match o.dest.as_deref().and_then(|d| d.file_name()) {
                    Some(n) => format!("Scalanie: {}", n.to_string_lossy()),
                    None => label.to_string(),
                },
            };
            self.submit_now(o, l);
        }
        self.group_now = None;
    }

    pub fn submit_now(&mut self, op: Op, label: String) {
        let group = match self.group_now {
            Some(g) => g,
            None => self.new_group(),
        };
        let id = self.jobs.submit(op.clone());
        self.job_groups.insert(id, group);
        self.job_list.push(JobInfo {
            id,
            label,
            total: None,
            done: 0,
            current: String::new(),
            finished_at: None,
            error: None,
            op,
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
            if ek_core::replace_destroys_source(&ask.op.sources, &replaced) {
                return self.warn("Nie można zastąpić: zastępowany element zawiera to, co kopiujesz lub przenosisz.", cx);
            }
            self.submit_plan(&ask.op, &ask.label, &ask.plan, &answers);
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
        self.submit(j.op, j.label);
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

    fn look_for_lockers(&mut self, job: u64, cx: &mut Context<Self>) {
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

    fn listen_jobs(&mut self, cx: &mut Context<Self>) {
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

    fn on_job_event(&mut self, ev: JobEvent, cx: &mut Context<Self>) {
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
            JobEvent::Finished { id, affected_dirs } => self.finish_job(id, None, affected_dirs, cx),
            JobEvent::Failed { id, error, affected_dirs } => {
                self.finish_job(id, Some(error), affected_dirs, cx);
                self.look_for_lockers(id, cx);
            }
            JobEvent::Cancelled { id } => {
                if let Some(j) = self.job_list.iter_mut().find(|j| j.id == id) {
                    j.cancelled = true;
                }
                self.finish_job(id, Some("Anulowano".into()), vec![], cx)
            }
        }
        cx.notify();
    }

    pub(crate) fn finish_job(&mut self, id: u64, error: Option<String>, dirs: Vec<PathBuf>, cx: &mut Context<Self>) {
        let mut done_op = None;
        if let Some(j) = self.job_list.iter_mut().find(|j| j.id == id) {
            j.finished_at = Some(Instant::now());
            if error.is_none() {
                done_op = Some(j.op.clone());
            }
            j.error = error;
        }
        // What it did, for Ctrl+Z (also the part done before a failure or cancel).
        let results = self.jobs.take_results(id);
        if let Some(group) = self.job_groups.remove(&id)
            && let Some(j) = self.job_list.iter().find(|j| j.id == id)
        {
            let steps = ek_core::undo::steps_for(&j.op.kind, &results);
            let label = j.label.clone();
            self.undo.push(group, &label, steps);
        }
        // A finished move leaves nothing to paste.
        if let Some(op) = done_op.as_ref().filter(|op| op.kind == OpKind::Move) {
            let moved = op.sources.clone();
            cx.background_spawn(async move { ek_shell::clipboard_clear_cut(&moved) }).detach();
        }
        // Tags follow renamed / moved items and go away with deleted ones.
        if let Some(op) = done_op
            && self.labels.apply_op(&op)
        {
            self.labels_changed(cx);
        }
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
            let verb = if op.kind == OpKind::Move { "Przenoszenie" } else { "Kopiowanie" };
            self.submit(op, format!("{verb} {n} {}", elements(n)));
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
                let label = format!("{} {} {}", if cut { "Przenoszenie" } else { "Kopiowanie" }, n, elements(n));
                ws.submit(Op { kind, sources: paths, dest: Some(dest) }, label);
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
                text: format!("Zaznaczone są WSZYSTKIE kopie w {wiped} grupach duplikatów — z tych plików nie zostanie żaden. Usunąć {n} {}?", elements(n)),
                op: Op { kind, sources: paths, dest: None },
            });
        } else if permanent {
            self.confirm = Some(Confirm {
                text: format!("Usunąć trwale {n} {}? Tego nie da się cofnąć.", elements(n)),
                op: Op { kind: OpKind::DeletePermanent, sources: paths, dest: None },
            });
        } else if self.settings.confirm_recycle {
            self.confirm = Some(Confirm {
                text: format!("Przenieść {n} {} do Kosza?", elements(n)),
                op: Op { kind: OpKind::Recycle, sources: paths, dest: None },
            });
        } else {
            self.submit(Op { kind: OpKind::Recycle, sources: paths, dest: None }, format!("Do Kosza: {n} {}", elements(n)));
        }
        cx.notify();
    }

    pub fn confirm_yes(&mut self, cx: &mut Context<Self>) {
        if let Some(c) = self.confirm.take() {
            let label = match c.op.kind {
                OpKind::DeletePermanent => "Usuwanie".to_string(),
                _ => "Do Kosza".to_string(),
            };
            self.submit(c.op, label);
        }
        cx.notify();
    }

    pub fn new_folder(&mut self, cx: &mut Context<Self>) {
        let dir = self.current_dir();
        if dir.as_os_str().is_empty() || ek_core::virt::is_virtual(&dir) {
            return;
        }
        let name = unique_name(&dir, "Nowy folder");
        self.pending_rename = Some(dir.join(&name));
        self.submit(Op { kind: OpKind::NewFolder { name }, sources: vec![], dest: Some(dir) }, "Nowy folder".into());
        cx.notify();
    }

    /// Create an empty "Nowy dokument tekstowy.txt" off the UI thread, then rename it inline.
    pub fn new_text_file(&mut self, cx: &mut Context<Self>) {
        let dir = self.current_dir();
        if dir.as_os_str().is_empty() || ek_core::virt::is_virtual(&dir) {
            return;
        }
        let task = cx.background_spawn(async move {
            let name = unique_name(&dir, "Nowy dokument tekstowy.txt");
            let path = dir.join(&name);
            std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map(|_| path).map_err(|e| format!("Nie udało się utworzyć pliku: {e}"))
        });
        self._bg.push(cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |ws, cx| match res {
                Ok(path) => {
                    let group = ws.new_group();
                    ws.undo.push(group, "Nowy dokument", vec![ek_core::undo::Step::Recycle(path.clone())]);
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

    fn begin_rename_path(&mut self, p: &Path, cx: &mut Context<Self>) {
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

    fn on_rename_input(&mut self, _: &Entity<TextInput>, ev: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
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
                        "Zmiana nazwy".into(),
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

    // ---------- path bar & filter ----------

    pub fn begin_path_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cur = self.current_dir().to_string_lossy().into_owned();
        let len = cur.len();
        self.path_input.update(cx, |i, cx| i.set_text(cur, Some(0..len), cx));
        self.path_editing = true;
        self.path_input.read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn on_path_input(&mut self, _: &Entity<TextInput>, ev: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            InputEvent::Submit(t) => {
                let raw = t.trim().trim_matches('"').to_string();
                self.path_editing = false;
                self.list_focus.focus(window, cx);
                if raw.eq_ignore_ascii_case("ten komputer") {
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
                            ws.warnings.push(format!("Nie znaleziono: {raw}"));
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

    fn on_filter_input(&mut self, _: &Entity<TextInput>, ev: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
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

    // ---------- settings ----------

    pub fn apply_settings(&mut self, cx: &mut Context<Self>) {
        ek_shell::dialog_bridge::set_active(self.settings.dialog_bridge);
        cx.set_global(crate::theme::resolve(&self.settings, &self.themes, self.system_dark));
        bind(&self.settings.keymap, cx);
        self.policy = policy_from(&self.settings);
        let ids: Vec<u64> = self.views.keys().copied().collect();
        for id in ids {
            self.recompute(id, cx);
        }
        cx.refresh_windows();
    }

    pub fn save_settings(&mut self) {
        if let Err(e) = settings::save(&self.settings_dir, &self.settings) {
            self.warnings.push(format!("Nie udało się zapisać ustawień: {e}"));
        }
    }

    /// Hand-edited settings/theme files apply live.
    fn watch_settings(&mut self, cx: &mut Context<Self>) {
        let dir = self.settings_dir.clone();
        let _ = std::fs::create_dir_all(&dir);
        let (tx, mut rx) = mpsc::unbounded::<()>();
        let tx2 = tx.clone();
        ek_shell::watch(&dir, CancelToken::new(), move || {
            let _ = tx.unbounded_send(());
        });
        ek_shell::watch(&dir.join(settings::THEMES_DIR), CancelToken::new(), move || {
            let _ = tx2.unbounded_send(());
        });
        self._bg.push(cx.spawn(async move |this, cx| {
            while rx.next().await.is_some() {
                while let Ok(()) = rx.try_recv() {}
                let ok = this.update(cx, |ws, cx| {
                    if ws.settings_dirty || !ws.dirty_themes.is_empty() {
                        return;
                    }
                    // Another window may have tagged something.
                    if let Some(l) = ek_core::labels::Labels::read(&ws.settings_dir.join("labels.toml")) {
                        ws.labels = l;
                        cx.notify();
                    }
                    match settings::reload(&ws.settings_dir) {
                        Ok((mut s, themes, warnings)) => {
                            if s.favorites.is_empty() {
                                s.favorites = platform::known_folders();
                            }
                            if s != ws.settings || themes != ws.themes {
                                ws.settings = s;
                                ws.themes = themes;
                                ws.warnings.extend(warnings);
                                ws.apply_settings(cx);
                            }
                        }
                        // Mid-edit or typo: keep current settings, leave the file alone.
                        Err(e) => {
                            if ws.warnings.last() != Some(&e) {
                                ws.warnings.push(e);
                            }
                            cx.notify();
                        }
                    }
                });
                if ok.is_err() {
                    break;
                }
            }
        }));
    }

    pub fn toggle_hidden(&mut self, cx: &mut Context<Self>) {
        self.settings.show_hidden = !self.settings.show_hidden;
        self.save_settings();
        let ids: Vec<u64> = self.views.keys().copied().collect();
        for id in ids {
            self.recompute(id, cx);
        }
    }

    pub fn save_size_cache(&self) {
        let _ = self.sizes.save_cache(&self.settings_dir.join("sizes-cache.json"));
    }

    // ---------- action handlers ----------

    fn register_actions<E: InteractiveElement>(&self, el: E, cx: &mut Context<Self>) -> E {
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
            .on_action(cx.listener(|ws, _: &Undo, w, cx| ws.undo_last(w, cx)))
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

    pub fn go_history(&mut self, back: bool, cx: &mut Context<Self>) {
        let id = self.active_id();
        let h = &mut self.tabs.active_tab_mut().history;
        let p = if back { h.back() } else { h.forward() }.map(Path::to_path_buf);
        if let Some(p) = p {
            let tab = self.tabs.active_tab_mut();
            tab.selection.clear();
            tab.filter.clear();
            self.filter_input.update(cx, |i, cx| i.set_text("", None, cx));
            self.path_editing = false;
            self.renaming = None;
            self.load(id, p, cx);
        }
    }

    /// Closing (or quitting) kills running file operations: the first attempt only
    /// warns, a second one within ten seconds goes through.
    pub fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.job_list.iter().all(|j| j.finished_at.is_some()) || self.close_warned.is_some_and(|t| t.elapsed() < Duration::from_secs(10)) {
            return true;
        }
        self.close_warned = Some(Instant::now());
        self.warn("Trwa operacja na plikach i zamknięcie może ją przerwać. Zamknij jeszcze raz, jeśli na pewno chcesz.", cx);
        false
    }

    pub fn go_up(&mut self, cx: &mut Context<Self>) {
        let cur = self.current_dir();
        if cur.as_os_str().is_empty() {
            return;
        }
        let up = ek_core::parent(&cur).unwrap_or_default();
        self.navigate(up, cx);
        // Re-select the folder we came from (once it is listed).
        let id = self.active_id();
        self.tabs.active_tab_mut().selection.select_only(Arc::from(cur.as_path()));
        self.set_pending_select(id, cur);
    }

    /// "Otwórz plik ustawień" link on the settings page: opens settings.toml in the editor.
    pub fn open_settings_file(&mut self, cx: &mut Context<Self>) {
        let f = self.settings_dir.join(settings::SETTINGS_FILE);
        if !f.exists() {
            self.save_settings();
        }
        open_bg(f, cx);
        cx.notify();
    }
}

/// `ShellExecuteEx` can block (slow share, slow handler): never on the UI thread.
pub fn open_bg(path: PathBuf, cx: &mut App) {
    cx.background_spawn(async move { ek_shell::open(&path) }).detach();
}

/// True when the active tab shows "Ten komputer" (drive entries must not be deleted/renamed/cut).
fn is_this_pc(ws: &Workspace) -> bool {
    ws.active_view().is_some_and(|v| v.is_this_pc())
}

/// Most subfolder matches the search box shows.
pub const DEEP_MAX: usize = 3000;

/// One letter would match nearly everything below the folder: start at two.
pub fn deep_worth_it(query: &str) -> bool {
    query.trim().chars().count() >= 2
}

pub fn elements(n: usize) -> &'static str {
    match n {
        1 => "element",
        n if (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100)) => "elementy",
        _ => "elementów",
    }
}

fn expand(raw: &str) -> PathBuf {
    let mut s = raw.to_string();
    for var in ["USERPROFILE", "APPDATA", "LOCALAPPDATA", "TEMP", "SystemRoot", "ProgramFiles"] {
        let pat = format!("%{var}%");
        if s.to_lowercase().contains(&pat.to_lowercase()) {
            if let Ok(v) = std::env::var(var) {
                let i = s.to_lowercase().find(&pat.to_lowercase()).unwrap_or(0);
                s.replace_range(i..i + pat.len(), &v);
            }
        }
    }
    if let Some(rest) = s.strip_prefix('~') {
        return platform::home_dir().join(rest.trim_start_matches(['/', '\\']));
    }
    PathBuf::from(s)
}

fn policy_from(s: &Settings) -> SizePolicy {
    let p = &s.size_policy;
    SizePolicy {
        skip_network: p.skip_network,
        skip_removable: p.skip_removable,
        skip_system_root: p.skip_system_root,
        skip_paths: p.skip_paths.clone(),
        ..SizePolicy::default()
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.remember_session(cx);
        self.focus_password(window, cx);
        let t = tokens(cx).clone();
        let layout = self.settings.layout.clone();
        let a = self.settings.appearance.clone();
        // Backdrop can change live (Mica/blur); title bar style needs a restart.
        if self.applied_backdrop != Some(a.backdrop) {
            window.set_background_appearance(crate::theme::backdrop(a.backdrop));
            self.applied_backdrop = Some(a.backdrop);
        }
        let card = a.content_style == ek_core::settings::ContentStyle::Card;
        let custom_title = a.title_bar == ek_core::settings::TitleBar::Custom;
        let sidebar = if layout.sidebar_visible { Some(self.render_sidebar(window, cx).into_any_element()) } else { None };
        let main = div().flex().flex_col().flex_1().min_w_0().h_full();
        let main = match self.settings_page.clone() {
            Some(page) => main.child(page),
            None => {
                // Folder or tab change: the list fades in (one opacity on the container, never per row).
                let list_key = crate::anim::key((self.active_id(), self.current_dir()));
                let dual = self.dual.is_some();
                let list = div().flex().flex_col().flex_1().min_w_0().h_full().child(self.render_lists(window, cx));
                // Two panes: no fade when focus moves between them.
                let list_key = if dual { crate::anim::key(0u8) } else { list_key };
                let pane = self.render_side_pane(&t, window, cx);
                main.child(self.render_toolbar(window, cx)).child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_1()
                        .min_h_0()
                        .child(crate::anim::enter(
                            list,
                            crate::anim::id("list-fade", list_key),
                            &t,
                            crate::anim::CONTENT,
                            |d, v| d.opacity(crate::anim::fade(v, 0.35)),
                        ))
                        .children(pane),
                )
                    .children(self.render_pick_bar(cx))
                    .children(self.render_update_bar(cx))
                    .when(layout.status_bar, |d| d.child(self.render_status(cx)))
            }
        };
        // Card style: the list sits on a raised rounded surface over the window chrome.
        let main = if card {
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .pb(t.spacing)
                .when(layout.sidebar_visible && layout.sidebar_side == ek_core::settings::Side::Left, |d| d.pr(t.spacing))
                .when(layout.sidebar_visible && layout.sidebar_side == ek_core::settings::Side::Right, |d| d.pl(t.spacing))
                .when(!layout.sidebar_visible, |d| d.px(t.spacing))
                .when(!custom_title, |d| d.pt(t.spacing))
                .child(
                    main.rounded(t.radius * 1.6)
                        .bg(t.bg)
                        .border_1()
                        .raised(&t, crate::theme::Elevation::Low)
                        .overflow_hidden(),
                )
                .into_any_element()
        } else {
            main.bg(t.bg).into_any_element()
        };
        let mut row = div().flex().flex_row().flex_1().min_h_0().w_full();
        row = match (sidebar, layout.sidebar_side) {
            (Some(s), ek_core::settings::Side::Left) => row.child(s).child(main),
            (Some(s), ek_core::settings::Side::Right) => row.child(main).child(s),
            (None, _) => row.child(main),
        };
        let body = div()
            .flex()
            .flex_col()
            .size_full()
            .when(custom_title, |d| d.child(self.render_titlebar(window, cx)))
            .child(row);
        let root = div()
            .id("workspace")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .bg(if card { t.sidebar } else { t.bg })
            .text_color(t.text)
            .font_family(t.font_family.clone())
            .when_some(t.font_weight, |d, w| d.font_weight(w))
            .text_size(t.font_size)
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|ws, _, _, cx| {
                if ws.menu.take().is_some() | ws.dropdown.take().is_some() {
                    cx.notify();
                }
            }))
            .child(match t.tint {
                // Tint is laid over the base color, under the content.
                Some(tint) => div().size_full().bg(tint).child(body).into_any_element(),
                None => body.into_any_element(),
            })
            .children(self.render_jobs(cx))
            .children(self.render_warnings(cx))
            .children(self.render_confirm(cx))
            .children(self.render_conflict(cx))
            .children(self.render_batch_rename(cx))
            .children(self.render_disk_map(window, cx))
            .children(self.render_tidy(cx))
            .children(self.render_password(cx))
            .children(self.render_search(cx))
            .children(self.render_quick_look(window, cx))
            .children(self.render_menu(window, cx))
            .children(self.render_dropdown(cx));
        if self.settings_open() {
            // File actions must not act on the hidden list; ctrl-, closes the page, except
            // while a shortcut is being recorded (then the keystroke goes to the recorder).
            return root.on_action(cx.listener(|ws, _: &OpenSettings, w, cx| {
                if ws.settings_capturing(cx) {
                    cx.propagate();
                } else {
                    ws.close_settings(w, cx);
                }
            }));
        }
        self.register_actions(root, cx)
    }
}


#[cfg(test)]
mod mouse_tests {
    use super::*;

    #[test]
    fn side_buttons_go_back_and_forward() {
        assert_eq!(mouse_history(MouseButton::Navigate(NavigationDirection::Back)), Some(true));
        assert_eq!(mouse_history(MouseButton::Navigate(NavigationDirection::Forward)), Some(false));
        assert_eq!(mouse_history(MouseButton::Left), None);
        assert_eq!(mouse_history(MouseButton::Middle), None);
    }
}
