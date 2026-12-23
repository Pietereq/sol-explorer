//! Folder size engine.
//!
//! A small pool of worker threads computes recursive folder sizes, highest
//! priority first. Each folder is walked iteratively (explicit stack, no
//! recursion) and symlinks / junctions / mount points are never followed, so
//! link loops terminate and nothing is counted twice. Unreadable subfolders make
//! the total `Partial`. Totals of every subfolder are cached as well, so opening
//! a child later is instant. All state lookups are in-memory: `state()` never
//! touches the disk and is safe to call from the UI thread.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet};
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crossbeam_channel::{Receiver, Sender};
use serde::{Deserialize, Serialize};

use crate::listing::{long_path, read_dir_raw, RawEntry};
use crate::{CancelToken, EntryKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeState {
    Pending,
    Computing { so_far: u64 },
    Done(u64),
    /// Some subfolders could not be read; the real size is at least this.
    Partial(u64),
    /// Not computed automatically because of [`SizePolicy`]; click to compute.
    Skipped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Priority {
    Background = 1,
    Visible = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DriveKind {
    Fixed,
    Removable,
    Network,
    Other,
}

/// When folder sizes are computed automatically.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SizePolicy {
    pub skip_network: bool,
    pub skip_removable: bool,
    pub skip_system_root: bool,
    /// Folders (and everything below them) that are only computed on click.
    pub skip_paths: Vec<PathBuf>,
    /// Root of the system drive (`%SystemDrive%\` on Windows, `/` elsewhere).
    /// Machine specific, therefore not stored in settings.
    #[serde(skip, default = "default_system_root")]
    pub system_root: PathBuf,
}

fn default_system_root() -> PathBuf {
    #[cfg(windows)]
    {
        let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
        PathBuf::from(format!("{}\\", drive.trim_end_matches('\\')))
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("/")
    }
}

impl Default for SizePolicy {
    fn default() -> Self {
        Self {
            skip_network: true,
            skip_removable: true,
            skip_system_root: true,
            skip_paths: Vec::new(),
            system_root: default_system_root(),
        }
    }
}

/// Windows-style comparison key: case-insensitive, `/` == `\`, no trailing
/// separator, no `\\?\` prefix.
fn norm(p: &Path) -> String {
    let mut s = p.to_string_lossy().replace('/', "\\").to_lowercase();
    if let Some(rest) = s.strip_prefix(r"\\?\unc\") {
        s = format!(r"\\{rest}");
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        s = rest.to_string();
    }
    s.trim_end_matches('\\').to_string()
}

impl SizePolicy {
    /// Should the size of `dir` (on a drive of kind `drive`) be computed
    /// without the user asking for it?
    pub fn should_auto(&self, dir: &Path, drive: DriveKind) -> bool {
        if self.skip_network && drive == DriveKind::Network {
            return false;
        }
        if self.skip_removable && drive == DriveKind::Removable {
            return false;
        }
        let d = norm(dir);
        if self.skip_system_root && d == norm(&self.system_root) {
            return false;
        }
        !self.skip_paths.iter().any(|sp| {
            let sp = norm(sp);
            d == sp || d.starts_with(&format!("{sp}\\"))
        })
    }
}

// ---------------------------------------------------------------- walking ---

type Reader<'a> = &'a dyn Fn(&Path, &mut dyn FnMut(RawEntry) -> bool) -> io::Result<()>;
type WalkResult = Vec<(PathBuf, SizeState, Option<SystemTime>)>;

const PROGRESS_EVERY: Duration = Duration::from_millis(100);

/// Computes the size of `root` and of every folder below it. Returns `None`
/// when cancelled. The first element is `root`; folders whose size came from
/// `cached` are not repeated in the result. `progress` gets the running total
/// at most every 100 ms.
pub(crate) fn walk(
    root: &Path,
    cancel: &CancelToken,
    reader: Reader<'_>,
    cached: &dyn Fn(&Path, Option<SystemTime>) -> Option<SizeState>,
    progress: &mut dyn FnMut(u64),
) -> Option<WalkResult> {
    struct Node {
        path: PathBuf,
        parent: usize,
        own: u64,
        partial: bool,
        mtime: Option<SystemTime>,
        from_cache: bool,
    }
    if cancel.is_cancelled() {
        return None;
    }
    let root_md = std::fs::symlink_metadata(long_path(root));
    let root_mtime = root_md.as_ref().ok().and_then(|m| m.modified().ok());
    if matches!(&root_md, Ok(m) if m.file_type().is_symlink()) {
        return Some(vec![(root.to_path_buf(), SizeState::Done(0), root_mtime)]);
    }
    let mut nodes = vec![Node {
        path: root.to_path_buf(),
        parent: usize::MAX,
        own: 0,
        partial: false,
        mtime: root_mtime,
        from_cache: false,
    }];
    let mut stack = vec![0usize];
    let mut seen = 0u64;
    let mut last = Instant::now();
    while let Some(i) = stack.pop() {
        if cancel.is_cancelled() {
            return None;
        }
        let dir = nodes[i].path.clone();
        let mut own = 0u64;
        let mut children: Vec<(OsString, Option<SystemTime>)> = Vec::new();
        let res = reader(&dir, &mut |e| {
            match e.kind {
                EntryKind::File => own += e.size,
                EntryKind::Dir => children.push((e.name, e.modified)),
                EntryKind::Link => {} // never followed, never counted
            }
            !cancel.is_cancelled()
        });
        if cancel.is_cancelled() {
            return None;
        }
        if res.is_err() {
            nodes[i].partial = true;
        }
        nodes[i].own = own;
        seen += own;
        for (name, mtime) in children {
            let path = dir.join(&name);
            let idx = nodes.len();
            let mut node = Node {
                path,
                parent: i,
                own: 0,
                partial: false,
                mtime,
                from_cache: false,
            };
            match cached(&node.path, mtime) {
                Some(SizeState::Done(n)) => {
                    node.own = n;
                    node.from_cache = true;
                    seen += n;
                }
                Some(SizeState::Partial(n)) => {
                    node.own = n;
                    node.partial = true;
                    node.from_cache = true;
                    seen += n;
                }
                _ => stack.push(idx),
            }
            nodes.push(node);
        }
        if last.elapsed() >= PROGRESS_EVERY {
            progress(seen);
            last = Instant::now();
        }
    }
    // Children always have a larger index than their parent, so one reverse
    // pass aggregates totals bottom-up.
    let mut total: Vec<u64> = nodes.iter().map(|n| n.own).collect();
    let mut partial: Vec<bool> = nodes.iter().map(|n| n.partial).collect();
    for i in (1..nodes.len()).rev() {
        let p = nodes[i].parent;
        total[p] = total[p].saturating_add(total[i]);
        partial[p] |= partial[i];
    }
    Some(
        nodes
            .into_iter()
            .enumerate()
            .filter(|(i, n)| *i == 0 || !n.from_cache)
            .map(|(i, n)| {
                let st = if partial[i] {
                    SizeState::Partial(total[i])
                } else {
                    SizeState::Done(total[i])
                };
                (n.path, st, n.mtime)
            })
            .collect(),
    )
}

// ----------------------------------------------------------------- engine ---

struct Cached {
    state: SizeState,
    mtime: Option<SystemTime>,
}

struct Running {
    id: u64,
    root: PathBuf,
    prio: Priority,
    cancel: CancelToken,
    /// Something inside the tree was invalidated while it was walked.
    dirty: bool,
}

#[derive(Default)]
struct State {
    cache: BTreeMap<PathBuf, Cached>,
    queue: BinaryHeap<(Priority, Reverse<u64>, PathBuf)>,
    /// Live queue entries; heap items not matching this are stale.
    queued: HashMap<PathBuf, (Priority, u64)>,
    running: Vec<Running>,
    seq: u64,
    shutdown: bool,
}

struct Inner {
    st: Mutex<State>,
    cv: Condvar,
    subs: Mutex<Vec<Sender<(PathBuf, SizeState)>>>,
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn emit(&self, path: &Path, state: SizeState) {
        let mut subs = self.subs.lock().unwrap_or_else(|e| e.into_inner());
        subs.retain(|s| s.send((path.to_path_buf(), state)).is_ok());
    }
}

fn is_final(s: SizeState) -> bool {
    matches!(s, SizeState::Done(_) | SizeState::Partial(_))
}

fn enqueue(st: &mut State, dir: PathBuf, prio: Priority) {
    st.seq += 1;
    let seq = st.seq;
    st.queued.insert(dir.clone(), (prio, seq));
    st.queue.push((prio, Reverse(seq), dir));
}

/// Background folder-size calculator. Dropping it stops the workers.
pub struct SizeEngine {
    inner: Arc<Inner>,
}

impl SizeEngine {
    pub fn new(threads: usize) -> Self {
        let inner = Arc::new(Inner {
            st: Mutex::new(State::default()),
            cv: Condvar::new(),
            subs: Mutex::new(Vec::new()),
        });
        for n in 0..threads.max(1) {
            let inner = Arc::clone(&inner);
            // A failed spawn only means fewer workers; with none at all
            // requests stay Pending instead of crashing the app.
            let _ = std::thread::Builder::new()
                .name(format!("ek-sizes-{n}"))
                .spawn(move || worker(&inner));
        }
        Self { inner }
    }

    /// Queues `dirs` (already computed or queued at ≥ priority are ignored).
    /// A `Skipped` folder is computed when requested explicitly.
    pub fn request(&self, dirs: Vec<PathBuf>, priority: Priority) {
        let mut st = self.inner.lock();
        for d in dirs {
            match st.cache.get(&d).map(|c| c.state) {
                Some(s) if is_final(s) => continue,
                Some(SizeState::Computing { .. }) => {
                    for r in st.running.iter_mut().filter(|r| r.root == d) {
                        r.prio = r.prio.max(priority);
                    }
                    continue;
                }
                Some(SizeState::Skipped) => {
                    st.cache.remove(&d);
                }
                _ => {}
            }
            if matches!(st.queued.get(&d), Some((p, _)) if *p >= priority) {
                continue;
            }
            enqueue(&mut st, d, priority);
        }
        drop(st);
        self.inner.cv.notify_all();
    }

    /// Marks folders as `Skipped` (policy said "on click only") unless they
    /// already have a result or are queued.
    pub fn mark_skipped(&self, dirs: Vec<PathBuf>) {
        let mut st = self.inner.lock();
        for d in dirs {
            if st.cache.contains_key(&d) || st.queued.contains_key(&d) {
                continue;
            }
            st.cache.insert(
                d.clone(),
                Cached {
                    state: SizeState::Skipped,
                    mtime: None,
                },
            );
            self.inner.emit(&d, SizeState::Skipped);
        }
    }

    /// In-memory lookup only; never touches the disk.
    pub fn state(&self, dir: &Path) -> SizeState {
        self.inner
            .lock()
            .cache
            .get(dir)
            .map_or(SizeState::Pending, |c| c.state)
    }

    /// Forgets `path`, every ancestor and every descendant (their totals may
    /// have changed). Walks in progress over that tree are redone.
    pub fn invalidate(&self, path: &Path) {
        let mut st = self.inner.lock();
        let below: Vec<PathBuf> = st
            .cache
            .range(path.to_path_buf()..)
            .take_while(|(k, _)| k.starts_with(path))
            .map(|(k, _)| k.clone())
            .collect();
        for k in below {
            st.cache.remove(&k);
            if k == path {
                self.inner.emit(&k, SizeState::Pending);
            }
        }
        for a in path.ancestors().skip(1) {
            if st.cache.remove(a).is_some() {
                self.inner.emit(a, SizeState::Pending);
            }
        }
        for r in st.running.iter_mut() {
            if path.starts_with(&r.root) || r.root.starts_with(path) {
                r.dirty = true;
            }
        }
    }

    /// Drops queued work and cancels running work with priority strictly
    /// below `priority`. Cancelled folders go back to `Pending`.
    /// Forget `path` and its ancestors only (its contents changed); subfolder totals stay.
    pub fn invalidate_shallow(&self, path: &Path) {
        let mut st = self.inner.lock();
        for a in path.ancestors() {
            if st.cache.remove(a).is_some() {
                self.inner.emit(a, SizeState::Pending);
            }
        }
        for r in st.running.iter_mut() {
            if path.starts_with(&r.root) {
                r.dirty = true;
            }
        }
    }

    /// Drop every queued scan and cancel running ones (e.g. when leaving a folder).
    pub fn cancel_all(&self) {
        let mut st = self.inner.lock();
        st.queued.clear();
        st.queue.clear();
        for r in st.running.iter() {
            r.cancel.cancel();
        }
    }

    pub fn cancel_below(&self, priority: Priority) {
        let mut st = self.inner.lock();
        st.queued.retain(|_, (p, _)| *p >= priority);
        st.queue.retain(|(p, _, _)| *p >= priority);
        for r in st.running.iter().filter(|r| r.prio < priority) {
            r.cancel.cancel();
        }
    }

    /// Every state change: `Computing` (throttled), `Done`, `Partial`,
    /// `Skipped`, and `Pending` after cancel/invalidate.
    pub fn subscribe(&self) -> Receiver<(PathBuf, SizeState)> {
        let (tx, rx) = crossbeam_channel::unbounded();
        self.inner
            .subs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(tx);
        rx
    }

    /// Writes finished results (JSON) atomically: temp file, then rename.
    pub fn save_cache(&self, file: &Path) -> io::Result<()> {
        let entries: Vec<CacheEntry> = {
            let st = self.inner.lock();
            st.cache
                .iter()
                .filter_map(|(p, c)| {
                    let (size, partial) = match c.state {
                        SizeState::Done(n) => (n, false),
                        SizeState::Partial(n) => (n, true),
                        _ => return None,
                    };
                    let d = c.mtime?.duration_since(UNIX_EPOCH).ok()?;
                    Some(CacheEntry {
                        path: p.to_str()?.to_string(),
                        size,
                        partial,
                        secs: d.as_secs(),
                        nanos: d.subsec_nanos(),
                    })
                })
                .collect()
        };
        let data = serde_json::to_vec(&CacheFile {
            version: CACHE_VERSION,
            entries,
        })
        .map_err(io::Error::other)?;
        if let Some(parent) = file.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let mut tmp = file.as_os_str().to_owned();
        tmp.push(".tmp");
        std::fs::write(&tmp, data)?;
        std::fs::rename(&tmp, file)
    }

    /// Loads a cache written by [`save_cache`](Self::save_cache). Blocking
    /// (stats every cached folder): call it off the UI thread. An entry is
    /// used only if the folder's mtime is unchanged and no cached folder below
    /// it changed. Missing or broken files are ignored.
    pub fn load_cache(&self, file: &Path) {
        let Ok(data) = std::fs::read(file) else { return };
        let Ok(cf) = serde_json::from_slice::<CacheFile>(&data) else { return };
        if cf.version != CACHE_VERSION {
            return;
        }
        let mut valid = Vec::new();
        let mut stale_ancestors: HashSet<PathBuf> = HashSet::new();
        for e in cf.entries {
            let path = PathBuf::from(e.path);
            let saved = UNIX_EPOCH.checked_add(Duration::new(e.secs, e.nanos));
            let now = std::fs::symlink_metadata(long_path(&path))
                .and_then(|m| m.modified())
                .ok();
            if saved.is_some() && now == saved {
                let state = if e.partial {
                    SizeState::Partial(e.size)
                } else {
                    SizeState::Done(e.size)
                };
                valid.push((path, state, saved));
            } else {
                stale_ancestors.extend(path.ancestors().skip(1).map(Path::to_path_buf));
            }
        }
        let mut st = self.inner.lock();
        for (path, state, mtime) in valid {
            if stale_ancestors.contains(&path) {
                continue;
            }
            st.cache.entry(path).or_insert(Cached { state, mtime });
        }
    }
}

impl Drop for SizeEngine {
    fn drop(&mut self) {
        let mut st = self.inner.lock();
        st.shutdown = true;
        for r in &st.running {
            r.cancel.cancel();
        }
        drop(st);
        self.inner.cv.notify_all();
    }
}

const CACHE_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct CacheFile {
    version: u32,
    entries: Vec<CacheEntry>,
}

#[derive(Serialize, Deserialize)]
struct CacheEntry {
    path: String,
    size: u64,
    partial: bool,
    secs: u64,
    nanos: u32,
}

fn worker(inner: &Inner) {
    loop {
        // Pick the highest-priority live job.
        let (id, root, cancel) = {
            let mut st = inner.lock();
            let (root, prio) = loop {
                if st.shutdown {
                    return;
                }
                match st.queue.pop() {
                    Some((prio, Reverse(seq), path)) => {
                        if st.queued.get(&path) != Some(&(prio, seq)) {
                            continue; // stale heap entry
                        }
                        st.queued.remove(&path);
                        if st.cache.get(&path).is_some_and(|c| is_final(c.state)) {
                            continue;
                        }
                        break (path, prio);
                    }
                    None => st = inner.cv.wait(st).unwrap_or_else(|e| e.into_inner()),
                }
            };
            st.seq += 1;
            let id = st.seq;
            let cancel = CancelToken::new();
            st.running.push(Running {
                id,
                root: root.clone(),
                prio,
                cancel: cancel.clone(),
                dirty: false,
            });
            let computing = SizeState::Computing { so_far: 0 };
            st.cache.insert(
                root.clone(),
                Cached {
                    state: computing,
                    mtime: None,
                },
            );
            inner.emit(&root, computing);
            (id, root, cancel)
        };

        let cached = |p: &Path, mtime: Option<SystemTime>| {
            let st = inner.lock();
            st.cache
                .get(p)
                .filter(|c| is_final(c.state) && c.mtime.is_some() && c.mtime == mtime)
                .map(|c| c.state)
        };
        let mut progress = |so_far: u64| {
            let mut st = inner.lock();
            if cancel.is_cancelled() {
                return;
            }
            let state = SizeState::Computing { so_far };
            if let Some(c) = st.cache.get_mut(&root) {
                if matches!(c.state, SizeState::Computing { .. }) {
                    c.state = state;
                    inner.emit(&root, state);
                }
            }
        };
        let result = walk(&root, &cancel, &read_dir_raw, &cached, &mut progress);

        let mut st = inner.lock();
        let me = st
            .running
            .iter()
            .position(|r| r.id == id)
            .map(|i| st.running.swap_remove(i));
        if st.shutdown {
            return;
        }
        let clear_computing = |st: &mut State| {
            if st
                .cache
                .get(&root)
                .is_some_and(|c| matches!(c.state, SizeState::Computing { .. }))
            {
                st.cache.remove(&root);
            }
        };
        match (result, me) {
            (Some(results), Some(r)) if !r.dirty => {
                for (path, state, mtime) in results {
                    if path != root && st.queued.remove(&path).is_some() {
                        inner.emit(&path, state);
                    }
                    if path == root {
                        inner.emit(&path, state);
                    }
                    st.cache.insert(path, Cached { state, mtime });
                }
            }
            (Some(_), Some(r)) => {
                // Invalidated while walking: results may be stale, redo.
                clear_computing(&mut st);
                if !st.queued.contains_key(&root) {
                    enqueue(&mut st, root.clone(), r.prio);
                }
                drop(st);
                inner.cv.notify_all();
            }
            _ => {
                // Cancelled.
                clear_computing(&mut st);
                inner.emit(&root, SizeState::Pending);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{Duration, Instant};

    fn write(p: &Path, n: usize) {
        fs::write(p, vec![0u8; n]).unwrap();
    }

    /// Polls until `dir` reaches a final state (Done/Partial) or 10 s pass.
    fn wait_final(e: &SizeEngine, dir: &Path) -> SizeState {
        let start = Instant::now();
        loop {
            let s = e.state(dir);
            if matches!(s, SizeState::Done(_) | SizeState::Partial(_)) {
                return s;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "timeout: {s:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn nested() -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        write(&t.path().join("a"), 10);
        write(&t.path().join("b"), 20);
        fs::create_dir(t.path().join("sub")).unwrap();
        write(&t.path().join("sub").join("c"), 30);
        t
    }

    #[test]
    fn sums_nested() {
        let t = nested();
        let e = SizeEngine::new(2);
        let rx = e.subscribe();
        e.request(vec![t.path().to_path_buf()], Priority::Visible);
        assert_eq!(wait_final(&e, t.path()), SizeState::Done(60));
        assert_eq!(e.state(&t.path().join("sub")), SizeState::Done(30));
        let got: Vec<_> = rx.try_iter().collect();
        assert!(got.contains(&(t.path().to_path_buf(), SizeState::Done(60))));
    }

    #[cfg(unix)]
    #[test]
    fn does_not_follow_links() {
        let t = nested();
        std::os::unix::fs::symlink(t.path(), t.path().join("sub").join("loop")).unwrap();
        std::os::unix::fs::symlink(t.path().join("a"), t.path().join("a_link")).unwrap();
        let e = SizeEngine::new(1);
        e.request(vec![t.path().to_path_buf()], Priority::Visible);
        assert_eq!(wait_final(&e, t.path()), SizeState::Done(60));
    }

    #[cfg(unix)]
    #[test]
    fn denied_is_partial() {
        use std::os::unix::fs::PermissionsExt;
        let t = nested();
        let locked = t.path().join("locked");
        fs::create_dir(&locked).unwrap();
        write(&locked.join("hidden"), 1000);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read_dir(&locked).is_ok() {
            // running as root: permissions are not enforced
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
            eprintln!("denied_is_partial skipped: running as root");
            return;
        }
        let e = SizeEngine::new(1);
        e.request(vec![t.path().to_path_buf()], Priority::Visible);
        let s = wait_final(&e, t.path());
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(s, SizeState::Partial(60));
    }

    /// Same scenario as `denied_is_partial`, but the denial is injected so it
    /// is exercised even when the tests run as root.
    #[test]
    fn denied_is_partial_injected() {
        let t = nested();
        let deny = t.path().join("sub");
        let reader = |d: &Path, f: &mut dyn FnMut(RawEntry) -> bool| {
            if d == deny {
                Err(io::Error::from(io::ErrorKind::PermissionDenied))
            } else {
                read_dir_raw(d, f)
            }
        };
        let r = walk(t.path(), &CancelToken::new(), &reader, &|_, _| None, &mut |_| {})
            .expect("not cancelled");
        assert_eq!(r[0].0, t.path());
        assert_eq!(r[0].1, SizeState::Partial(30));
    }

    #[test]
    fn invalidate_clears_ancestors() {
        let t = nested();
        let e = SizeEngine::new(1);
        e.request(vec![t.path().to_path_buf()], Priority::Visible);
        wait_final(&e, t.path());
        e.invalidate(&t.path().join("sub").join("x"));
        assert_eq!(e.state(t.path()), SizeState::Pending);
        assert_eq!(e.state(&t.path().join("sub")), SizeState::Pending);
    }

    #[test]
    fn invalidate_shallow_keeps_subfolder_totals() {
        // A change inside a folder (watcher event) changes that folder's and its ancestors'
        // totals, but not the totals of its untouched subfolders.
        let t = nested();
        let e = SizeEngine::new(1);
        e.request(vec![t.path().to_path_buf()], Priority::Visible);
        wait_final(&e, t.path());
        e.invalidate_shallow(t.path());
        assert_eq!(e.state(t.path()), SizeState::Pending);
        assert_eq!(e.state(&t.path().join("sub")), SizeState::Done(30));
    }

    #[test]
    fn cancel_all_drops_queued_visible_work() {
        let e = SizeEngine::new(1);
        let dirs: Vec<PathBuf> = (0..50).map(|i| PathBuf::from(format!("/nonexistent-ek/{i}"))).collect();
        e.request(dirs.clone(), Priority::Visible);
        e.cancel_all();
        let st = e.inner.lock();
        assert!(st.queue.is_empty() && st.queued.is_empty());
    }

    #[test]
    fn policy_skips_network_and_system_root() {
        let p = SizePolicy {
            system_root: PathBuf::from("C:\\"),
            ..SizePolicy::default()
        };
        assert!(p.skip_system_root && p.skip_network && p.skip_removable);
        assert!(!p.should_auto(Path::new("C:\\"), DriveKind::Fixed));
        assert!(!p.should_auto(Path::new("c:"), DriveKind::Fixed));
        assert!(!p.should_auto(Path::new("\\\\srv\\share\\x"), DriveKind::Network));
        assert!(!p.should_auto(Path::new("E:\\photos"), DriveKind::Removable));
        assert!(p.should_auto(Path::new("C:\\Users\\me"), DriveKind::Fixed));
        assert!(p.should_auto(Path::new("D:\\"), DriveKind::Fixed));
        let off = SizePolicy {
            skip_system_root: false,
            ..p.clone()
        };
        assert!(off.should_auto(Path::new("C:\\"), DriveKind::Fixed));
        let paths = SizePolicy {
            skip_paths: vec![PathBuf::from("D:\\Games")],
            ..p
        };
        assert!(!paths.should_auto(Path::new("D:\\Games"), DriveKind::Fixed));
    }

    #[test]
    fn cache_roundtrip_respects_mtime() {
        let t = nested();
        // NTFS updates a folder's date in its parent's listing lazily; reading the
        // folder's own metadata brings the two in step.
        #[cfg(windows)]
        std::fs::metadata(t.path().join("sub")).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let file = cache.path().join("sizes.json");
        let e = SizeEngine::new(1);
        e.request(vec![t.path().to_path_buf()], Priority::Visible);
        wait_final(&e, t.path());
        e.save_cache(&file).unwrap();

        let e2 = SizeEngine::new(1);
        e2.load_cache(&file);
        assert_eq!(e2.state(t.path()), SizeState::Done(60));
        assert_eq!(e2.state(&t.path().join("sub")), SizeState::Done(30));

        // coarse filesystem timestamps: make sure the mtime really moves
        std::thread::sleep(Duration::from_millis(50));
        write(&t.path().join("sub").join("new"), 5);
        let e3 = SizeEngine::new(1);
        e3.load_cache(&file);
        assert_eq!(e3.state(&t.path().join("sub")), SizeState::Pending);
        // a stale descendant also invalidates its ancestors
        assert_eq!(e3.state(t.path()), SizeState::Pending);
    }

    #[test]
    fn walk_cancelled_returns_none() {
        let t = nested();
        let c = CancelToken::new();
        c.cancel();
        assert!(walk(t.path(), &c, &read_dir_raw, &|_, _| None, &mut |_| {}).is_none());
    }

    #[test]
    fn walk_reuses_cached_subdir() {
        let t = nested();
        let sub = t.path().join("sub");
        let cached = |p: &Path, _m: Option<SystemTime>| (p == sub).then_some(SizeState::Done(1000));
        let r = walk(t.path(), &CancelToken::new(), &read_dir_raw, &cached, &mut |_| {}).unwrap();
        assert_eq!(r[0].1, SizeState::Done(1030));
    }

    #[test]
    fn missing_cache_file_is_ignored() {
        let e = SizeEngine::new(1);
        e.load_cache(Path::new("/definitely/not/here.json"));
        assert_eq!(e.state(Path::new("/x")), SizeState::Pending);
    }

    #[test]
    fn skipped_until_requested() {
        let t = nested();
        let e = SizeEngine::new(1);
        e.mark_skipped(vec![t.path().to_path_buf()]);
        assert_eq!(e.state(t.path()), SizeState::Skipped);
        e.cancel_below(Priority::Visible);
        // a request overrides Skipped (click to compute)
        e.request(vec![t.path().to_path_buf()], Priority::Visible);
        assert_eq!(wait_final(&e, t.path()), SizeState::Done(60));
    }
}
