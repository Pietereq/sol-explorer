//! Root view: owns settings, tabs, folder views, the size engine and the job queue.
mod files;
mod input;
mod keys;
mod loading;
mod prefs;
mod render;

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
    /// Who carries out file operations (tests use one without the Windows shell).
    pub backend: Arc<dyn ek_core::FileOpBackend>,
}

impl Startup {
    pub fn load() -> Self {
        let dir = platform::settings_dir();
        let (mut settings, themes, warnings) = settings::load(&dir);
        if settings.favorites.is_empty() {
            settings.favorites = platform::known_folders();
        }
        Startup { settings, themes, warnings, dir, start: Default::default(), backend: Arc::new(ek_shell::ShellBackend) }
    }
}

/// The list of items a job left out, open in a window.
pub struct Report {
    pub label: String,
    pub issues: Vec<String>,
}

pub struct JobInfo {
    pub id: u64,
    pub label: String,
    pub total: Option<u64>,
    pub done: u64,
    pub current: String,
    pub finished_at: Option<Instant>,
    pub error: Option<String>,
    /// What was asked for, kept so a failed job can be retried.
    pub op: Op,
    /// The operations that carry it out (merging folders takes several).
    pub ops: Vec<Op>,
    /// Items the user chose to skip: they are in the report, but need no attention.
    pub skipped: usize,
    /// What was left out and why (filled in at the end).
    pub issues: Vec<String>,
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
    /// Operations started while a conflict was being asked about: their turn comes next.
    pub(crate) conflicts_waiting: std::collections::VecDeque<ConflictAsk>,
    /// Operations whose destination is being checked for taken names (in the background).
    pub(crate) scanning: usize,
    pub report: Option<Report>,
    /// The message (one of `warnings`) that is not a problem.
    pub good_news: Option<String>,
    /// A re-sort by size waiting for more sizes to come in.
    size_sort: Option<Task<()>>,
    /// A dialog was open in the last frame: the list gets the focus back when it closes.
    had_dialog: bool,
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
        let jobs = JobQueue::new(st.backend.clone());
        let path_input = cx.new(|cx| TextInput::new(ek_core::tr("Wpisz ścieżkę…", "Type a path…"), cx));
        let filter_input = cx.new(|cx| TextInput::new(ek_core::tr("Szukaj", "Search"), cx));
        let rename_input = cx.new(|cx| TextInput::new("", cx));
        let password_input = cx.new(|cx| TextInput::new(ek_core::tr("Hasło", "Password"), cx).masked());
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
            list_focus: cx.focus_handle().tab_stop(true).tab_index(0),
            policy: prefs::apply_global(&st.settings),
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
            conflicts_waiting: Default::default(),
            scanning: 0,
            report: None,
            good_news: None,
            size_sort: None,
            had_dialog: false,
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
            self.warnings.push(ek_core::trf!("Nie udało się zapisać tagów: {e}", "Could not save the tags: {e}"));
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
                ek_core::log::write(&format!("dialog: {e}"));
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

    /// Something on top of the window wants an answer.
    pub fn dialog_open(&self) -> bool {
        self.conflict.is_some() || self.confirm.is_some() || self.report.is_some() || self.tidy.is_some() || self.batch.is_some() || self.password_ask.is_some()
    }

    /// Tab: to the next control. From the list into an open dialog first.
    pub fn move_focus(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.renaming.is_some() {
            return;
        }
        if self.dialog_open() && self.list_focus.is_focused(window) {
            // The dialog is drawn last: with nothing focused, "previous" is its last button.
            window.blur(cx);
            return window.focus_prev(cx);
        }
        if forward { window.focus_next(cx) } else { window.focus_prev(cx) }
    }

    /// Files are being worked on (or are about to be).
    pub fn busy(&self) -> bool {
        self.scanning > 0 || self.undoing || self.job_list.iter().any(|j| j.finished_at.is_none())
    }

    /// Closing (or quitting) kills running file operations: the first attempt only
    /// warns, a second one within ten seconds goes through.
    pub fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.busy() || self.close_warned.is_some_and(|t| t.elapsed() < Duration::from_secs(10)) {
            return true;
        }
        self.close_warned = Some(Instant::now());
        self.warn(ek_core::tr("Trwa operacja na plikach i zamknięcie może ją przerwać. Zamknij jeszcze raz, jeśli na pewno chcesz.", "Files are still being worked on and closing may interrupt that. Close again if you are sure."), cx);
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
        1 => ek_core::tr("element", "item"),
        n if (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100)) => ek_core::tr("elementy", "items"),
        _ => ek_core::tr("elementów", "items"),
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
