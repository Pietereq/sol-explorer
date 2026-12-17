# Eksplorator v1 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A light, very fast Windows file explorer in Rust + GPUI with Arke-like looks, deep customization, folder sizes and Windows clipboard/drag-drop interop.

**Architecture:** Cargo workspace with three crates. `ek-core` is platform-independent logic (entries, listing, sorting, folder sizes, settings/theme/layout, navigation, job queue) and is fully unit-tested on any OS. `ek-shell` wraps Windows APIs (IFileOperation, drives, icons, clipboard, OLE drag-drop, shell context menu, open) behind `#[cfg(windows)]`, with a std-only fallback for non-Windows so the workspace still builds/tests on Linux. `ek-app` is the GPUI UI and the only crate that touches GPUI; all slow work runs on background executors and reaches the UI only as messages.

**Tech Stack:** Rust 1.97 stable, `gpui = "=0.3.0"`, `gpui_platform = "=0.3.0"`, `windows` crate (Win32 Shell/Ole/Storage features), `serde` + `toml`, `crossbeam-channel`, `rayon` (folder sizes), `notify`-free (use ReadDirectoryChangesW via `ek-shell`; std polling fallback), `tempfile` (tests).

**Spec:** `docs/superpowers/specs/2026-12-17-eksplorator-design.md`

## Global Constraints
- Windows 10/11 x64 is the only shipping target; workspace must still `cargo test -p ek-core` on Linux.
- No code, icons or assets copied from Arke (AGPL-3.0). License: MIT.
- UI thread never does filesystem I/O. Anything that can touch disk/network goes through a background task.
- Long paths: all Windows calls use `\\?\`-prefixed paths when length ≥ 248.
- Never permanently delete without an explicit confirmation; default delete = Recycle Bin.
- Settings live in `%APPDATA%\Eksplorator\settings.toml`, themes in `%APPDATA%\Eksplorator\themes\*.toml`. A broken file never crashes the app: fall back to defaults and show a warning.
- Success targets (measured manually on user's PC): 100 000-file folder first rows < 100 ms, full list < 1 s; idle RAM < 100 MB; no UI freeze > 50 ms during background work.
- Folder sizes auto-computed except network drives, removable drives and the system drive root (click to compute); exceptions editable in settings.
- Copy/move v1 uses system mechanisms (IFileOperation / CopyFileExW); "never slower than Explorer".
- Display/binary name `Eksplorator` (working name; one constant `APP_NAME` in `ek-core`).

## Review Focus
1. Folder with an access-denied subfolder (e.g. `C:\System Volume Information`) — listing shows it with a lock marker; size scan skips it and marks the total as partial (`SizeState::Partial`), never errors out. Test in Task 3.
2. Junction/symlink loops (`AppData\Local\Application Data` points to its parent) — size scanner never follows reparse points, terminates, doesn't double count. Test in Task 3.
3. Path longer than 260 chars — listing and size scan work. Test in Task 2.
4. Rename/new folder with invalid characters (`<>:"/\|?*`), reserved names (`CON`, `NUL`) or an existing name — rejected with a readable message, nothing changes on disk. Test in Task 6.
5. Folder content changes while it is listed/sorted (files added/removed) — list stays consistent, no panic on stale index. Test in Task 5 (selection by path, not index).

---

### Task 1: Workspace + entries and sorting (`ek-core`)

**Files:**
- Create: `Cargo.toml` (workspace, members `crates/*`, `[profile.release] lto = "fat", codegen-units = 1, panic = "abort", strip = true, opt-level = 3`)
- Create: `crates/ek-core/Cargo.toml`, `crates/ek-core/src/lib.rs`, `crates/ek-core/src/entry.rs`, `crates/ek-core/src/sort.rs`
- Create: `.gitignore`, `LICENSE` (MIT), `rust-toolchain.toml` (channel 1.97)

**Interfaces:**
- Produces:
  - `pub const APP_NAME: &str = "Eksplorator";`
  - `pub enum EntryKind { File, Dir, Link }`
  - `pub struct Entry { pub name: Arc<str>, pub path: Arc<Path>, pub kind: EntryKind, pub size: u64, pub modified: Option<SystemTime>, pub hidden: bool, pub system: bool, pub readonly: bool, pub denied: bool, pub ext: Arc<str> /* lowercase, no dot */ }`
  - `pub enum SortKey { Name, Size, Modified, Kind }`, `pub struct SortSpec { pub key: SortKey, pub ascending: bool, pub dirs_first: bool }` (Default: Name, asc, dirs_first)
  - `pub fn sort_entries(entries: &mut [Entry], spec: SortSpec, dir_sizes: &dyn Fn(&Path) -> Option<u64>)`
  - `pub fn natural_cmp(a: &str, b: &str) -> Ordering` — case-insensitive, digit runs compared numerically (Windows "logical" order).

- [ ] **Step 1: Write failing tests** in `sort.rs`:
  - `natural_order`: sorting `["file10","File2","file1"]` → `["file1","File2","file10"]`.
  - `dirs_first`: dir `"z"` before file `"a"` when `dirs_first`, after when not.
  - `size_sort_uses_dir_sizes`: dir with dir_sizes=500 sorts between files 100 and 900; dir with `None` sorts as 0.
  - `descending_reverses_within_groups`: dirs still first when descending.
- [ ] **Step 2:** `cargo test -p ek-core` → FAIL (missing items).
- [ ] **Step 3:** Implement. Sort is stable; ties broken by `natural_cmp` on name.
- [ ] **Step 4:** `cargo test -p ek-core` → PASS.
- [ ] **Step 5:** `git init` (first task only) and commit "core: entries and sorting".

### Task 2: Streaming directory listing (`ek-core::listing`)

**Files:** Create `crates/ek-core/src/listing.rs`, `crates/ek-core/src/cancel.rs`

**Interfaces:**
- Consumes: `Entry`, `EntryKind`.
- Produces:
  - `#[derive(Clone)] pub struct CancelToken(Arc<AtomicBool>)` with `new()`, `cancel()`, `is_cancelled() -> bool`.
  - `pub enum ListEvent { Batch(Vec<Entry>), Done { total: usize }, Error(String) }`
  - `pub fn list_dir(dir: &Path, batch: usize, cancel: &CancelToken, out: &mut dyn FnMut(ListEvent))` — blocking; caller runs it on a background thread. First batch sent after `batch.min(256)` entries, later batches of `batch`.
  - `pub fn long_path(p: &Path) -> PathBuf` — adds `\\?\` (or `\\?\UNC\`) on Windows when len ≥ 248; identity elsewhere.
  - On Windows uses `ek-shell`-free raw `FindFirstFileExW(FindExInfoBasic, FIND_FIRST_EX_LARGE_FETCH)` via `windows` crate behind `cfg(windows)`; elsewhere `std::fs::read_dir` with `symlink_metadata`.

- [ ] **Step 1: Write failing tests** (tempfile):
  - `lists_all_in_batches`: 1 000 files, batch 100 → first event is `Batch` of ≤ 256, sum of batch lengths = 1 000, last event `Done{total:1000}`.
  - `cancel_stops_early`: cancel inside the first `Batch` callback → no more `Batch` events after it.
  - `missing_dir_reports_error`: nonexistent path → exactly one `Error`.
  - `long_path_works`: nested dirs to total path length > 300 chars, file at the bottom is listed.
  - `link_kind`: (unix-only `#[cfg(unix)]`) symlink reported as `EntryKind::Link`.
- [ ] **Step 2:** run → FAIL.
- [ ] **Step 3:** implement.
- [ ] **Step 4:** run → PASS. Also `cargo check -p ek-core --target x86_64-pc-windows-msvc` → OK.
- [ ] **Step 5:** commit "core: streaming listing".

### Task 3: Folder size engine (`ek-core::sizes`)

**Files:** Create `crates/ek-core/src/sizes.rs`

**Interfaces:**
- Consumes: `CancelToken`, `long_path`.
- Produces:
  - `pub enum SizeState { Pending, Computing { so_far: u64 }, Done(u64), Partial(u64) /* some subdirs denied */, Skipped /* by policy, click to compute */ }`
  - `pub struct SizeEngine` — `pub fn new(threads: usize) -> Self`; `pub fn request(&self, dirs: Vec<PathBuf>, priority: Priority)`; `pub fn state(&self, dir: &Path) -> SizeState`; `pub fn invalidate(&self, path: &Path)` (drops cached entries for path and every ancestor); `pub fn cancel_below(&self, priority: Priority)`; `pub fn subscribe(&self) -> crossbeam_channel::Receiver<(PathBuf, SizeState)>`.
  - `pub enum Priority { Visible = 2, Background = 1 }`.
  - `pub struct SizePolicy { pub skip_network: bool, pub skip_removable: bool, pub skip_system_root: bool, pub skip_paths: Vec<PathBuf> }` + `pub fn should_auto(&self, dir: &Path, drive: DriveKind) -> bool`; `pub enum DriveKind { Fixed, Removable, Network, Other }`.
  - Persistent cache: `pub fn save_cache(&self, file: &Path) -> io::Result<()>`, `pub fn load_cache(&self, file: &Path)`; an entry is reused only if the dir's mtime matches.
- Algorithm: worker pool pops highest priority; each dir walked iteratively (explicit stack, no recursion), never follows reparse points/symlinks, sums logical file sizes, reports `Computing` at most every 100 ms; subdir totals are stored too, so opening a child later is instant.

- [ ] **Step 1: Write failing tests**:
  - `sums_nested`: tree with files 10+20 at root and 30 in sub → root `Done(60)`, sub `Done(30)`.
  - `does_not_follow_links` (`cfg(unix)`): symlink loop `a/loop -> a` → terminates, `Done` equals real file sum.
  - `denied_is_partial` (`cfg(unix)`, chmod 000 subdir, skip if running as root): result `Partial(n)`.
  - `invalidate_clears_ancestors`: after invalidate of `root/sub/x`, `state(root)` is `Pending`.
  - `policy_skips_network_and_system_root`: `should_auto("C:\\", Fixed)` false when `skip_system_root` and system drive is C:; `Network` false; ordinary `Fixed` dir true.
  - `cache_roundtrip_respects_mtime`: saved+loaded cache returns `Done` for unchanged dir; after adding a file (mtime change) returns `Pending`.
- [ ] **Step 2:** run → FAIL.
- [ ] **Step 3:** implement (rayon or plain threads + `crossbeam-channel`; cache format = `bincode`-free simple TOML/JSON is fine, builder's choice).
- [ ] **Step 4:** run → PASS.
- [ ] **Step 5:** commit "core: folder size engine".

### Task 4: Settings, theme, layout, keybindings (`ek-core::settings`)

**Files:** Create `crates/ek-core/src/settings/{mod.rs,theme.rs,layout.rs,keys.rs}`, `crates/ek-core/assets/themes/{noc.toml,dzien.toml,grafit.toml}` (dark default "Noc", light "Dzień", dark gray "Grafit").

**Interfaces:**
- Produces:
  - `pub struct Theme { pub name: String, pub colors: Colors, pub radius: f32, pub spacing: f32, pub font_family: String, pub font_size: f32, pub row_height: f32, pub background_image: Option<PathBuf>, pub background_tint: Option<Rgba> }`
  - `pub struct Colors { pub bg, bg_elevated, sidebar, text, text_muted, accent, accent_text, border, selection, hover, danger: Rgba }`, `pub struct Rgba(pub u32)` parsed from `"#rrggbb"`/`"#rrggbbaa"`.
  - `pub struct Layout { pub sidebar_visible: bool, pub sidebar_side: Side, pub sidebar_width: f32, pub sidebar_sections: Vec<SidebarSection> /* ordered, hidden ones omitted */, pub toolbar: Vec<ToolbarButton>, pub columns: Vec<Column>, pub density: Density, pub status_bar: bool }` with enums `Side {Left, Right}`, `SidebarSection {Tabs, Favorites, Drives, Recent}`, `ToolbarButton {Back, Forward, Up, Refresh, NewFolder, Cut, Copy, Paste, Rename, Delete, ToggleHidden, Settings}`, `Column { kind: ColumnKind, width: f32 }`, `ColumnKind {Name, Size, Modified, Kind}`, `Density {Compact, Normal, Comfortable}`.
  - `pub struct Keymap(pub Vec<(String /*e.g. "ctrl-c"*/, Action)>)` with `pub enum Action { Copy, Cut, Paste, Delete, DeletePermanent, Rename, NewFolder, NewTab, CloseTab, NextTab, PrevTab, Back, Forward, Up, Refresh, FocusPath, FocusFilter, SelectAll, ToggleHidden, OpenSettings, ComputeSizes }` — default bindings match Windows Explorer (`ctrl-c/x/v`, `delete`, `shift-delete`, `f2`, `ctrl-shift-n`, `ctrl-t`, `ctrl-w`, `ctrl-tab`, `ctrl-shift-tab`, `alt-left/right/up`, `f5`, `ctrl-l`, `ctrl-f`, `ctrl-a`, `ctrl-h`, `ctrl-,`).
  - `pub struct Settings { pub theme: String, pub layout: Layout, pub keymap: Keymap, pub show_hidden: bool, pub size_policy: SizePolicy, pub favorites: Vec<PathBuf>, pub confirm_recycle: bool }`
  - `pub fn load(dir: &Path) -> (Settings, Vec<Theme>, Vec<String> /*warnings*/)` — missing file → defaults written out; unparsable file → defaults + warning, original kept as `settings.toml.bak`; unknown fields ignored; missing fields defaulted (`#[serde(default)]` everywhere).
  - `pub fn save(dir: &Path, s: &Settings) -> io::Result<()>` — write temp file then rename (atomic).
- [ ] **Step 1: Write failing tests**: `defaults_when_missing` (file created, equals `Settings::default()`); `broken_file_falls_back` (garbage → defaults, one warning, `.bak` exists); `partial_file_merges` (only `show_hidden = true` → rest default); `color_parse` (`"#ff8800"` → `0xff8800ff`, `"#12345678"` ok, `"red"` → error); `bundled_themes_parse` (3 themes load, names Noc/Dzień/Grafit); `roundtrip`.
- [ ] **Step 2–4:** fail → implement → pass.
- [ ] **Step 5:** commit "core: settings, themes, layout, keymap".

### Task 5: Navigation, tabs, filter, selection (`ek-core::nav`)

**Files:** Create `crates/ek-core/src/nav.rs`, `crates/ek-core/src/filter.rs`

**Interfaces:**
- Consumes: `Entry`, `SortSpec`.
- Produces:
  - `pub struct History` — `navigate(&mut self, p: PathBuf)`, `back() -> Option<&Path>`, `forward() -> Option<&Path>`, `current() -> &Path`, `can_back()/can_forward()`; navigating after back truncates forward.
  - `pub fn parent(p: &Path) -> Option<PathBuf>` (drive root → `None`, i.e. "This PC").
  - `pub struct Tab { pub id: u64, pub history: History, pub sort: SortSpec, pub filter: String, pub selection: Selection }`; `pub struct Tabs { pub tabs: Vec<Tab>, pub active: usize }` with `open(path) -> u64`, `close(id)` (never closes the last tab), `activate(id)`, `next()/prev()` wrapping, `move_tab(from, to)`.
  - `pub struct Selection { paths: IndexSet<Arc<Path>>, anchor: Option<Arc<Path>> }` — keyed by path, not index; `select_only`, `toggle`, `extend_to(view: &[Entry], target)`, `retain_existing(view: &[Entry])`, `paths() -> Vec<Arc<Path>>`.
  - `pub fn filter_entries<'a>(all: &'a [Entry], query: &str) -> Vec<usize>` — case-insensitive substring; `*`/`?` wildcards when present.
  - `pub struct RecentList` (max 20, dedup, most-recent first).
- [ ] **Step 1: Write failing tests**: `history_back_forward_truncate`; `parent_of_root_is_none` (Windows-style `C:\` under `cfg(windows)`, `/` on unix); `close_last_tab_keeps_one`; `selection_survives_reorder` (select "b", re-sort view, still "b"); `selection_drops_removed` (`retain_existing` after "b" removed → empty); `extend_range` (anchor "a", extend to "c" over view a,b,c,d → a,b,c); `filter_wildcards` (`"*.rs"` matches `main.rs` not `rs.txt`); `recent_dedup_cap`.
- [ ] **Step 2–4:** fail → implement → pass.
- [ ] **Step 5:** commit "core: navigation, tabs, selection, filter".

### Task 6: File operation jobs (`ek-core::jobs`)

**Files:** Create `crates/ek-core/src/jobs.rs`, `crates/ek-core/src/names.rs`

**Interfaces:**
- Produces:
  - `pub enum OpKind { Copy, Move, Recycle, DeletePermanent, Rename { new_name: String }, NewFolder { name: String } }`
  - `pub struct Op { pub kind: OpKind, pub sources: Vec<PathBuf>, pub dest: Option<PathBuf> }`
  - `pub enum JobEvent { Started { id: u64, total_bytes: Option<u64> }, Progress { id: u64, done_bytes: u64, current: PathBuf }, Finished { id: u64, affected_dirs: Vec<PathBuf> }, Failed { id: u64, error: String, affected_dirs: Vec<PathBuf> }, Cancelled { id: u64 } }`
  - `pub trait FileOpBackend: Send + Sync { fn run(&self, op: &Op, cancel: &CancelToken, progress: &mut dyn FnMut(u64, &Path)) -> Result<(), String>; }`
  - `pub struct StdBackend;` (pure std implementation: same-volume move = `rename`; copy via `std::fs::copy` recursive; Recycle unsupported → error on non-Windows).
  - `pub struct JobQueue` — `new(backend: Arc<dyn FileOpBackend>) -> Self`, `submit(op) -> u64`, `cancel(id)`, `subscribe() -> Receiver<JobEvent>`; jobs run one at a time per destination volume, in parallel across volumes.
  - `pub fn validate_name(name: &str) -> Result<(), NameError>` with `NameError { Empty, InvalidChar(char), Reserved, TrailingDotOrSpace, TooLong }` and Polish `Display` messages.
  - `pub fn unique_name(dir: &Path, wanted: &str) -> String` — `"plik.txt"` → `"plik (2).txt"`, `"Nowy folder"` → `"Nowy folder (2)"`.
  - Paste into same folder copies as `unique_name`; copy onto an existing name in another folder → v1 policy: auto-rename with `unique_name` (conflict dialog is v2).
- [ ] **Step 1: Write failing tests**: `validate_rejects` (`"a<b"`, `"CON"`, `"nul.txt"`, `"x."`, `""`); `unique_name_increments` (existing `plik.txt`, `plik (2).txt` → `plik (3).txt`); `rename_to_existing_fails_and_keeps_files`; `copy_dir_recursive_with_progress` (progress bytes sum = total); `move_same_volume_is_rename`; `cancel_mid_copy` (cancel after first progress → `Cancelled`, no partial dest file left: backend copies to `name.ekpart` then renames); `affected_dirs_reported` (src parent + dest).
- [ ] **Step 2–4:** fail → implement → pass.
- [ ] **Step 5:** commit "core: file operation jobs".

### Task 7: Windows shell layer (`ek-shell`)

**Files:** Create `crates/ek-shell/Cargo.toml`, `crates/ek-shell/src/{lib.rs,fileop.rs,drives.rs,icons.rs,clipboard.rs,dragdrop.rs,context_menu.rs,open.rs,watch.rs}`

**Interfaces:**
- Consumes: `FileOpBackend`, `Op`, `DriveKind`, `CancelToken`.
- Produces (all `#[cfg(windows)]` real impls; non-Windows stubs return `Err("unsupported")` / empty so the workspace builds):
  - `pub struct ShellBackend;` implementing `FileOpBackend` with `IFileOperation` (`FOF_NOCONFIRMMKDIR | FOFX_NOMINIMIZEBOX | FOF_SILENT | FOF_NOERRORUI`, plus `FOFX_RECYCLEONDELETE` for Recycle; all sources of one op passed in one `IShellItemArray` → one `PerformOperations`), progress via `IFileOperationProgressSink`. Same-volume move → `MoveFileExW` fast path. Runs on its own STA thread.
  - `pub struct Drive { pub root: PathBuf, pub label: String, pub kind: DriveKind, pub total: u64, pub free: u64 }`; `pub fn drives() -> Vec<Drive>`; `pub fn drive_kind(path: &Path) -> DriveKind`; `pub fn system_drive() -> PathBuf`.
  - `pub fn icon_for(path: &Path, is_dir: bool, size_px: u32) -> Option<IconImage>`; `pub struct IconImage { pub width: u32, pub height: u32, pub bgra: Vec<u8> }`; cache key = extension (or full path for `exe/lnk/ico/url`).
  - `pub fn clipboard_set_files(paths: &[PathBuf], cut: bool) -> Result<(), String>` (CF_HDROP + "Preferred DropEffect"); `pub fn clipboard_get_files() -> Option<(Vec<PathBuf>, bool /*cut*/)>`.
  - `pub fn start_drag(hwnd: isize, paths: &[PathBuf]) -> DropResult` (`DoDragDrop` with shell `IDataObject` from `SHCreateDataObject`); `pub fn register_drop_target(hwnd: isize, on_drop: Box<dyn Fn(Vec<PathBuf>, DropEffect, (i32,i32))>, on_hover: Box<dyn Fn((i32,i32)) -> DropEffect>)`; `pub enum DropEffect { None, Copy, Move, Link }`.
  - `pub fn show_shell_menu(hwnd: isize, paths: &[PathBuf], screen_pos: (i32,i32))` (IContextMenu via `SHCreateDefaultContextMenu`, `TrackPopupMenuEx`, `InvokeCommand`).
  - `pub fn open(path: &Path)` (`ShellExecuteExW`, verb default), `pub fn reveal_properties(paths)` (`SHMultiFileProperties`).
  - `pub fn watch(dir: &Path, cancel: CancelToken, on_change: impl Fn() + Send + 'static)` (`ReadDirectoryChangesW`, debounced 150 ms); non-Windows: 1 s mtime polling.
- [ ] **Step 1:** Write non-Windows stub tests (`stubs_compile_and_return_unsupported`) and a `#[cfg(windows)] #[ignore]` smoke test per function for local runs (`cargo test -p ek-shell -- --ignored` on Windows).
- [ ] **Step 2:** `cargo test -p ek-shell` on Linux → FAIL then implement stubs → PASS.
- [ ] **Step 3:** Implement Windows bodies.
- [ ] **Step 4:** `cargo check -p ek-shell --target x86_64-pc-windows-msvc` → OK; Windows CI runs ignored smoke tests (Task 12).
- [ ] **Step 5:** commit "shell: windows integration layer".

### Task 8: App shell: window, theme tokens, sidebar, path bar, file list (`ek-app`)

**Files:** Create `crates/ek-app/Cargo.toml` (bin `eksplorator`, `windows_subsystem = "windows"` in release), `crates/ek-app/src/{main.rs,app.rs,theme.rs,sidebar.rs,pathbar.rs,file_list.rs,text_input.rs,status_bar.rs}`, `crates/ek-app/build.rs` (icon + manifest: PerMonitorV2 DPI, long paths aware).

**Interfaces:**
- Consumes: everything from `ek-core`, `ek-shell::{drives, icon_for, open, watch}`.
- Produces:
  - `struct Workspace` (root GPUI entity) owning `Tabs`, `Settings`, `Vec<Theme>`, `SizeEngine`, `JobQueue`; `fn active_view(&self) -> &FolderView`.
  - `struct FolderView { dir: PathBuf, all: Vec<Entry>, visible: Vec<usize> /*after filter+sort*/, loading: bool, cancel: CancelToken }` — `fn load(&mut self, dir, cx)` spawns `list_dir` on `cx.background_executor()` and appends batches via channel; re-sorts in background when > 5 000 entries.
  - `struct ThemeTokens` built from `Theme`; every element reads colors/radius/spacing/row height from it (no hard-coded colors outside `theme.rs`). Changing `Settings.theme` re-renders immediately.
  - `text_input.rs`: single-line input adapted from GPUI's `examples/input.rs` (used by path bar, filter, rename).
  - File list: `uniform_list` rows, columns from `Layout.columns`, size column shows file size or `SizeState` (spinner text "liczenie…", "kliknij, by policzyć" for `Skipped`, `≥` prefix for `Partial`), human sizes `1,2 MB` (Polish decimal comma, binary units KB/MB/GB).
  - Sidebar sections in `Layout.sidebar_sections` order: Tabs (vertical), Favorites, Drives (with free space bar), Recent.
  - Path bar: breadcrumb segments; click → navigate; click empty area / `ctrl-l` → text mode with Enter to go, Esc to cancel.
  - Visible directories are requested from `SizeEngine` with `Priority::Visible` on every scroll/render range change; leaving a folder calls `cancel_below(Visible)`.
- [ ] **Step 1:** `cargo run -p ek-app` on Windows (user) / `cargo check -p ek-app --target x86_64-pc-windows-msvc` here → window opens with sidebar, path bar, list of home folder.
- [ ] **Step 2:** Manual check list (user): open `C:\Windows\System32` (≈20k entries) — rows appear immediately, scrolling smooth; sizes of folders in `Documents` fill in; switching theme in `settings.toml` and saving updates the window live (file watch on settings dir).
- [ ] **Step 3:** commit "app: window, theme, sidebar, path bar, file list".

### Task 9: Interaction: keyboard, selection, operations, filter, jobs panel

**Files:** Create `crates/ek-app/src/{actions.rs,keymap.rs,jobs_panel.rs,context.rs,dialogs.rs}`; modify `file_list.rs`, `app.rs`.

**Interfaces:**
- Consumes: `Keymap`, `Action`, `JobQueue`, `ShellBackend`, `validate_name`, `unique_name`, `Selection`, `filter_entries`, `clipboard_*`, `show_shell_menu`.
- Produces: GPUI actions generated from `ek_core::settings::Action` (one `actions!` list), bound from `Keymap` at startup and on settings change.
  - Click / ctrl-click / shift-click selection; arrows, Home/End, PgUp/PgDn; type-to-jump (letters jump to first matching name); Enter opens (dir → navigate, file → `open`); Backspace = Up.
  - Inline rename (F2) with `validate_name` error shown under the field; new folder creates `unique_name("Nowy folder")` then enters rename.
  - Delete → Recycle (confirm only if `confirm_recycle`); Shift+Delete → modal confirm "Usunąć trwale N elementów? Tego nie da się cofnąć." → `DeletePermanent`.
  - Copy/Cut/Paste through the system clipboard (`clipboard_set_files/get_files`); Paste submits `Op` to `JobQueue`; `JobEvent::Finished/Failed` → `SizeEngine::invalidate` + reload affected dirs that are open.
  - Jobs panel (bottom right): per-job progress bar, bytes, current file, cancel button; auto-hides 2 s after the last job.
  - Filter field (`ctrl-f`): live `filter_entries`.
  - Right click: small own menu (Otwórz, Kopiuj, Wytnij, Wklej, Zmień nazwę, Usuń, Policz rozmiar, Właściwości, "Więcej opcji Windows…" → `show_shell_menu`).
- [ ] **Step 1:** Manual check list (user): every default shortcut from Task 4 works; copy in app → paste on Desktop works and vice versa; cut+paste moves; F2 with `a<b` shows error and changes nothing; Shift+Delete asks; 20 000 small files to Recycle completes without UI freeze, compare time with Explorer.
- [ ] **Step 2:** `cargo test --workspace` (Linux) still passes; Windows check passes.
- [ ] **Step 3:** commit "app: interactions, operations, jobs panel".

### Task 10: Drag and drop in/out

**Files:** Create `crates/ek-app/src/dnd.rs`; modify `file_list.rs`, `sidebar.rs`.

**Interfaces:**
- Consumes: `start_drag`, `register_drop_target`, `DropEffect`, `JobQueue`.
- Produces: drag from file list starts OLE drag after 4 px movement with current selection; drop target on the window: hovered folder row / sidebar favorite / drive highlights with accent; default effect = Move on same volume, Copy across volumes, Ctrl forces Copy, Shift forces Move (Explorer rules); drop on empty list area = current folder. Internal drags use the same OLE path (one code path).
- [ ] **Step 1:** Manual check list: drag file to Discord/browser upload uploads it; drag from Desktop into a folder row copies/moves per rules; drag onto a drive in sidebar copies.
- [ ] **Step 2:** commit "app: drag and drop".

### Task 11: Customization UI

**Files:** Create `crates/ek-app/src/settings_view/{mod.rs,appearance.rs,layout.rs,shortcuts.rs,sizes.rs}`

**Interfaces:**
- Consumes: `Settings`, `Theme`, `Layout`, `Keymap`, `SizePolicy`, `save`.
- Produces: settings opened as a tab-like page (`ctrl-,`) with sections:
  - Wygląd: theme picker (live), accent color + all `Colors` with hex inputs and swatches, radius/spacing/font size/row height sliders, font family, density, background image/tint; "Zapisz jako nowy motyw" → writes `themes/<name>.toml`; "Przywróć domyślne".
  - Układ: sidebar show/side/width; sidebar sections drag-to-reorder + toggles; toolbar buttons drag-to-reorder + toggles; columns toggle/reorder; status bar toggle.
  - Skróty: list of actions, click a row → press new key combo → conflict warning if already used.
  - Rozmiary folderów: toggles for the three policy exceptions + list of skipped paths.
  Every change applies live and is saved (debounced 500 ms) with `save`.
- [ ] **Step 1:** Manual check list: changing accent repaints instantly; reordering sidebar sections persists after restart; rebinding Copy to `ctrl-k` works immediately; corrupt `settings.toml` by hand → app starts with defaults and shows the warning banner.
- [ ] **Step 2:** commit "app: customization settings".

### Task 12: CI, README, benchmarks

**Files:** Create `.github/workflows/ci.yml`, `README.md` (Polish), `crates/ek-core/benches/listing.rs` (simple `std::time` harness binary under `examples/`, no criterion).

- `ci.yml`: on push/PR — job `linux`: `cargo test -p ek-core -p ek-shell`; job `windows` (`windows-latest`): `cargo build --release -p ek-app`, `cargo test --workspace`, `cargo test -p ek-shell -- --ignored`, upload `eksplorator.exe` artifact.
- `examples/bench_listing.rs`: creates N files in a temp dir (default 100 000), times first batch and full listing, prints ms; `examples/bench_sizes.rs`: times size of a given path.
- README: what it is, build (`cargo run --release -p ek-app`), shortcuts, settings file location, theme file format, license.
- [ ] **Step 1:** `cargo run --release -p ek-core --example bench_listing` → prints first-batch and total ms (user runs on Windows; targets < 100 ms / < 1 s).
- [ ] **Step 2:** commit "ci, readme, benchmarks".
