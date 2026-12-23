//! File operations (copy, move, delete, rename, new folder) run as background
//! jobs. Jobs targeting the same volume run one at a time; different volumes
//! run in parallel. The UI only sees `JobEvent`s.
use crate::cancel::CancelToken;
use crate::names::{unique_name, validate_name};
use crossbeam_channel::{Receiver, Sender};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpKind {
    Copy,
    Move,
    Recycle,
    DeletePermanent,
    Rename { new_name: String },
    NewFolder { name: String },
    /// Remove these folders, deepest first, but only the ones that are empty (never
    /// recursive; best effort). Cleans up after a merged move.
    RemoveEmptyDirs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Op {
    pub kind: OpKind,
    pub sources: Vec<PathBuf>,
    pub dest: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobEvent {
    Started { id: u64, total_bytes: Option<u64> },
    Progress { id: u64, done_bytes: u64, current: PathBuf },
    Finished { id: u64, affected_dirs: Vec<PathBuf> },
    Failed { id: u64, error: String, affected_dirs: Vec<PathBuf> },
    Cancelled { id: u64 },
}

/// Executes one operation. `progress(delta_bytes, current_path)` is called as
/// work advances; deltas sum to the bytes actually written. Must check
/// `cancel` regularly and return `Err` when it stops early.
pub trait FileOpBackend: Send + Sync {
    fn run(&self, op: &Op, cancel: &CancelToken, progress: &mut dyn FnMut(u64, &Path)) -> Result<(), String>;

    /// Bytes the op will report through `progress`, if knowable. Called on
    /// the worker thread before `run`. Default: walks the sources of a copy.
    fn estimate(&self, op: &Op, cancel: &CancelToken) -> Option<u64> {
        match op.kind {
            OpKind::Copy => Some(op.sources.iter().map(|s| tree_size(s, cancel)).sum()),
            _ => None,
        }
    }
}

/// Dirs whose listing changes when `op` succeeds (or partly succeeds), in
/// order, deduplicated: source parents first, then the destination.
pub fn affected_dirs(op: &Op) -> Vec<PathBuf> {
    let parents = || op.sources.iter().filter_map(|s| s.parent()).map(Path::to_path_buf);
    let mut v: Vec<PathBuf> = match op.kind {
        OpKind::Copy | OpKind::NewFolder { .. } => op.dest.iter().cloned().collect(),
        OpKind::Move => parents().chain(op.dest.iter().cloned()).collect(),
        OpKind::Recycle | OpKind::DeletePermanent | OpKind::Rename { .. } | OpKind::RemoveEmptyDirs => parents().collect(),
    };
    let mut seen = std::collections::HashSet::new();
    v.retain(|p| seen.insert(p.clone()));
    v
}

const CANCELLED: &str = "Anulowano";

thread_local! {
    static RESULTS: std::cell::RefCell<Vec<(PathBuf, PathBuf)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A backend reports where each source ended up (for undo); called on the thread
/// that runs the operation.
pub fn record_result(source: &Path, new: &Path) {
    RESULTS.with(|r| r.borrow_mut().push((source.to_path_buf(), new.to_path_buf())));
}

/// What this thread's operations recorded since the last call.
pub fn take_results() -> Vec<(PathBuf, PathBuf)> {
    RESULTS.with(|r| std::mem::take(&mut *r.borrow_mut()))
}

/// Move a file or tree to the free name `to`, copying when it is on another volume.
pub(crate) fn move_any(from: &Path, to: &Path) -> Result<(), String> {
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(e) if is_cross_device(&e) => {
            let mut buf = vec![0u8; CHUNK];
            copy_into_place(from, to, &CancelToken::new(), &mut |_, _| {}, &mut buf)?;
            remove_any(from).map_err(|e| io_msg("Skopiowano, ale nie można usunąć", from, e))
        }
        Err(e) => Err(io_msg("Nie można przenieść", from, e)),
    }
}
const CHUNK: usize = 1 << 20;

/// Pure-std backend. Copies go to a temporary `<name>.ekpart` sibling that is
/// renamed into place only when complete, so a cancelled or failed copy
/// leaves nothing behind. Same-volume move is a plain `rename`. The Recycle
/// Bin is not available here (Windows backend lives in `ek-shell`).
pub struct StdBackend;

impl FileOpBackend for StdBackend {
    fn run(&self, op: &Op, cancel: &CancelToken, progress: &mut dyn FnMut(u64, &Path)) -> Result<(), String> {
        match &op.kind {
            OpKind::Copy => {
                let dest = need_dest(op)?;
                let mut buf = vec![0u8; CHUNK];
                for src in &op.sources {
                    check(cancel)?;
                    let name = file_name(src)?;
                    refuse_into_itself(src, dest)?;
                    let target = dest.join(unique_name(dest, &name));
                    copy_into_place(src, &target, cancel, progress, &mut buf)?;
                    record_result(src, &target);
                }
                Ok(())
            }
            OpKind::Move => {
                let dest = need_dest(op)?;
                let mut buf = Vec::new();
                for src in &op.sources {
                    check(cancel)?;
                    let name = file_name(src)?;
                    std::fs::symlink_metadata(src).map_err(|e| io_msg("Nie znaleziono", src, e))?;
                    if src.parent() == Some(dest) {
                        continue; // moving into its own folder: nothing to do
                    }
                    refuse_into_itself(src, dest)?;
                    let target = dest.join(unique_name(dest, &name));
                    match std::fs::rename(src, &target) {
                        Ok(()) => progress(0, src),
                        Err(e) if is_cross_device(&e) => {
                            if buf.is_empty() {
                                buf = vec![0u8; CHUNK];
                            }
                            copy_into_place(src, &target, cancel, progress, &mut buf)?;
                            remove_any(src).map_err(|e| io_msg("Skopiowano, ale nie można usunąć oryginału", src, e))?;
                        }
                        Err(e) => return Err(io_msg("Nie można przenieść", src, e)),
                    }
                    record_result(src, &target);
                }
                Ok(())
            }
            OpKind::RemoveEmptyDirs => {
                for src in &op.sources {
                    // Plain remove_dir: refuses a folder that still has anything in it.
                    let _ = std::fs::remove_dir(src);
                }
                Ok(())
            }
            OpKind::Recycle => Err("Kosz nie jest dostępny w tym trybie — użyj trwałego usuwania".into()),
            OpKind::DeletePermanent => {
                for src in &op.sources {
                    check(cancel)?;
                    remove_any(src).map_err(|e| io_msg("Nie można usunąć", src, e))?;
                    progress(0, src);
                }
                Ok(())
            }
            OpKind::Rename { new_name } => {
                let [src] = op.sources.as_slice() else {
                    return Err("Zmiana nazwy wymaga dokładnie jednego elementu".into());
                };
                validate_name(new_name).map_err(|e| e.to_string())?;
                let old = file_name(src)?;
                if old == *new_name {
                    return Ok(());
                }
                let parent = src.parent().ok_or_else(|| format!("Nie można zmienić nazwy „{}”", src.display()))?;
                let target = parent.join(new_name);
                std::fs::symlink_metadata(src).map_err(|e| io_msg("Nie znaleziono", src, e))?;
                if std::fs::symlink_metadata(&target).is_ok() && !same_file(src, &target, &old, new_name) {
                    return Err(format!("Element o nazwie „{new_name}” już istnieje"));
                }
                std::fs::rename(src, &target).map_err(|e| io_msg("Nie można zmienić nazwy", src, e))?;
                record_result(src, &target);
                progress(0, &target);
                Ok(())
            }
            OpKind::NewFolder { name } => {
                let dest = need_dest(op)?;
                validate_name(name).map_err(|e| e.to_string())?;
                let target = dest.join(name);
                std::fs::create_dir(&target).map_err(|e| match e.kind() {
                    std::io::ErrorKind::AlreadyExists => format!("Element o nazwie „{name}” już istnieje"),
                    _ => io_msg("Nie można utworzyć folderu", &target, e),
                })?;
                record_result(dest, &target);
                progress(0, &target);
                Ok(())
            }
        }
    }
}

fn check(cancel: &CancelToken) -> Result<(), String> {
    if cancel.checkpoint() { Err(CANCELLED.into()) } else { Ok(()) }
}

fn need_dest(op: &Op) -> Result<&Path, String> {
    op.dest.as_deref().ok_or_else(|| "Brak folderu docelowego".to_string())
}

fn file_name(p: &Path) -> Result<String, String> {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).ok_or_else(|| format!("Nieprawidłowa ścieżka „{}”", p.display()))
}

fn io_msg(what: &str, p: &Path, e: std::io::Error) -> String {
    format!("{what} „{}”: {e}", p.display())
}

fn refuse_into_itself(src: &Path, dest: &Path) -> Result<(), String> {
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let is_dir = std::fs::symlink_metadata(src).map(|m| m.is_dir()).unwrap_or(false);
    if is_dir && canon(dest).starts_with(canon(src)) {
        return Err(format!("Nie można umieścić folderu „{}” w nim samym", src.display()));
    }
    Ok(())
}

/// Is `target` just `src` under a different spelling (case-only rename on a
/// case-insensitive file system)?
fn same_file(src: &Path, target: &Path, old: &str, new: &str) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let _ = (old, new);
        match (std::fs::symlink_metadata(src), std::fs::symlink_metadata(target)) {
            (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (src, target);
        old.to_lowercase() == new.to_lowercase()
    }
}

fn is_cross_device(e: &std::io::Error) -> bool {
    if e.kind() == std::io::ErrorKind::CrossesDevices {
        return true;
    }
    #[cfg(unix)]
    const XDEV: i32 = 18; // EXDEV
    #[cfg(windows)]
    const XDEV: i32 = 17; // ERROR_NOT_SAME_DEVICE
    #[cfg(not(any(unix, windows)))]
    const XDEV: i32 = -1;
    e.raw_os_error() == Some(XDEV)
}

/// Delete a file, link or whole tree without following links.
fn remove_any(p: &Path) -> std::io::Result<()> {
    let m = std::fs::symlink_metadata(p)?;
    if m.is_dir() {
        std::fs::remove_dir_all(p)
    } else {
        match std::fs::remove_file(p) {
            // a directory symlink/junction on Windows is removed as a dir
            Err(_) if cfg!(windows) && m.file_type().is_symlink() => std::fs::remove_dir(p),
            r => r,
        }
    }
}

fn part_path(target: &Path) -> PathBuf {
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut n = 1u32;
    loop {
        let p = if n == 1 { target.with_file_name(format!("{name}.ekpart")) } else { target.with_file_name(format!("{name}.{n}.ekpart")) };
        if std::fs::symlink_metadata(&p).is_err() {
            return p;
        }
        n += 1;
    }
}

/// Copy `src` (file, link or tree) to `<target>.ekpart`, then rename it to
/// `target`. On any error or cancel the temporary is removed.
fn copy_into_place(
    src: &Path,
    target: &Path,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(u64, &Path),
    buf: &mut [u8],
) -> Result<(), String> {
    let tmp = part_path(target);
    let r = copy_tree(src, &tmp, cancel, progress, buf)
        .and_then(|()| std::fs::rename(&tmp, target).map_err(|e| io_msg("Nie można zapisać", target, e)));
    if r.is_err() {
        let _ = remove_any(&tmp);
    }
    r
}

fn copy_tree(
    src: &Path,
    dst: &Path,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(u64, &Path),
    buf: &mut [u8],
) -> Result<(), String> {
    let m = std::fs::symlink_metadata(src).map_err(|e| io_msg("Nie znaleziono", src, e))?;
    if !m.is_dir() {
        return copy_leaf(src, dst, &m, cancel, progress, buf);
    }
    // iterative walk: deep trees can't overflow the stack; links never followed
    let mut stack = vec![(src.to_path_buf(), dst.to_path_buf())];
    while let Some((s, d)) = stack.pop() {
        check(cancel)?;
        std::fs::create_dir(&d).map_err(|e| io_msg("Nie można utworzyć folderu", &d, e))?;
        let rd = std::fs::read_dir(&s).map_err(|e| io_msg("Brak dostępu do", &s, e))?;
        for ent in rd {
            check(cancel)?;
            let ent = ent.map_err(|e| io_msg("Błąd odczytu", &s, e))?;
            let (sp, dp) = (ent.path(), d.join(ent.file_name()));
            let em = std::fs::symlink_metadata(&sp).map_err(|e| io_msg("Nie znaleziono", &sp, e))?;
            if em.is_dir() {
                stack.push((sp, dp));
            } else {
                copy_leaf(&sp, &dp, &em, cancel, progress, buf)?;
            }
        }
    }
    Ok(())
}

fn copy_leaf(
    src: &Path,
    dst: &Path,
    m: &std::fs::Metadata,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(u64, &Path),
    buf: &mut [u8],
) -> Result<(), String> {
    if m.file_type().is_symlink() {
        return copy_link(src, dst);
    }
    use std::io::{Read, Write};
    let mut r = std::fs::File::open(src).map_err(|e| io_msg("Nie można otworzyć", src, e))?;
    let mut w = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dst)
        .map_err(|e| io_msg("Nie można utworzyć", dst, e))?;
    loop {
        check(cancel)?;
        let n = match r.read(buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(io_msg("Błąd odczytu", src, e)),
        };
        w.write_all(&buf[..n]).map_err(|e| io_msg("Błąd zapisu", dst, e))?;
        progress(n as u64, src);
    }
    // best effort: keep modification time and read-only flag
    if let Ok(t) = m.modified() {
        let _ = w.set_modified(t);
    }
    drop(w);
    let _ = std::fs::set_permissions(dst, m.permissions());
    Ok(())
}

fn copy_link(src: &Path, dst: &Path) -> Result<(), String> {
    let to = std::fs::read_link(src).map_err(|e| io_msg("Nie można odczytać dowiązania", src, e))?;
    #[cfg(unix)]
    let r = std::os::unix::fs::symlink(&to, dst);
    #[cfg(windows)]
    let r = if std::fs::metadata(src).map(|m| m.is_dir()).unwrap_or(false) {
        std::os::windows::fs::symlink_dir(&to, dst)
    } else {
        std::os::windows::fs::symlink_file(&to, dst)
    };
    #[cfg(not(any(unix, windows)))]
    let r: std::io::Result<()> = Err(std::io::Error::from(std::io::ErrorKind::Unsupported));
    r.map_err(|e| io_msg("Nie można skopiować dowiązania", src, e))
}

/// Bytes of regular files under `p` (links not followed, unreadable parts skipped).
fn tree_size(p: &Path, cancel: &CancelToken) -> u64 {
    let Ok(m) = std::fs::symlink_metadata(p) else { return 0 };
    if !m.is_dir() {
        return if m.is_file() { m.len() } else { 0 };
    }
    let mut total = 0;
    let mut stack = vec![p.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for ent in rd.flatten() {
            if cancel.is_cancelled() {
                return total;
            }
            match ent.file_type() {
                Ok(t) if t.is_dir() => stack.push(ent.path()),
                Ok(t) if t.is_file() => total += ent.metadata().map(|m| m.len()).unwrap_or(0),
                _ => {}
            }
        }
    }
    total
}

/// Key identifying the volume of a path, from the path string alone:
/// `C:` for drive paths, `\\server\share` (lowercase) for UNC paths, with
/// `\\?\` and `\\?\UNC\` prefixes understood; `/` for anything else.
pub fn volume_key(p: &Path) -> String {
    let s = p.to_string_lossy().replace('/', "\\");
    let s = s.as_str();
    let unc_rest = if let Some(r) = s.strip_prefix(r"\\?\UNC\").or_else(|| s.strip_prefix(r"\\.\UNC\")) {
        Some(r)
    } else if let Some(r) = s.strip_prefix(r"\\?\").or_else(|| s.strip_prefix(r"\\.\")) {
        return drive_key(r).unwrap_or_else(|| "/".into());
    } else {
        s.strip_prefix(r"\\")
    };
    if let Some(r) = unc_rest {
        let mut parts = r.split('\\').filter(|x| !x.is_empty());
        return match (parts.next(), parts.next()) {
            (Some(server), Some(share)) => format!(r"\\{}\{}", server, share).to_lowercase(),
            (Some(server), None) => format!(r"\\{server}").to_lowercase(),
            _ => "/".into(),
        };
    }
    drive_key(s).unwrap_or_else(|| "/".into())
}

fn drive_key(s: &str) -> Option<String> {
    let b = s.as_bytes();
    (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':').then(|| format!("{}:", (b[0] as char).to_ascii_uppercase()))
}

/// Volume a job is serialized on: the destination's, else the first source's.
fn op_volume(op: &Op) -> String {
    op.dest.as_deref().or(op.sources.first().map(PathBuf::as_path)).map(volume_key).unwrap_or_else(|| "/".into())
}

struct Job {
    id: u64,
    op: Op,
    cancel: CancelToken,
}

struct Shared {
    backend: Arc<dyn FileOpBackend>,
    subscribers: Mutex<Vec<Sender<JobEvent>>>,
    tokens: Mutex<HashMap<u64, CancelToken>>,
    results: Mutex<HashMap<u64, Vec<(PathBuf, PathBuf)>>>,
}

impl Shared {
    fn emit(&self, ev: JobEvent) {
        let mut subs = lock(&self.subscribers);
        subs.retain(|tx| tx.send(ev.clone()).is_ok());
    }

    fn run_job(&self, job: Job) {
        let Job { id, op, cancel } = job;
        if cancel.is_cancelled() {
            self.emit(JobEvent::Cancelled { id });
            return;
        }
        let total_bytes = self.backend.estimate(&op, &cancel);
        self.emit(JobEvent::Started { id, total_bytes });
        let mut done = 0u64;
        let mut last_emit: Option<Instant> = None;
        take_results(); // nothing left over from an earlier job on this worker
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.backend.run(&op, &cancel, &mut |delta, current| {
                done += delta;
                if last_emit.is_none_or(|t| t.elapsed() >= PROGRESS_EVERY) {
                    last_emit = Some(Instant::now());
                    self.emit(JobEvent::Progress { id, done_bytes: done, current: current.to_path_buf() });
                }
            })
        }))
        .unwrap_or_else(|_| Err("Błąd wewnętrzny operacji na plikach".into()));
        let ev = match result {
            Ok(()) => JobEvent::Finished { id, affected_dirs: affected_dirs(&op) },
            Err(_) if cancel.is_cancelled() => JobEvent::Cancelled { id },
            Err(error) => JobEvent::Failed { id, error, affected_dirs: affected_dirs(&op) },
        };
        lock(&self.tokens).remove(&id);
        let results = take_results();
        if !results.is_empty() {
            lock(&self.results).insert(id, results);
        }
        self.emit(ev);
    }
}

const PROGRESS_EVERY: Duration = Duration::from_millis(33);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Background job runner. One worker thread per destination volume (created
/// on first use); jobs on a volume run in submission order, volumes run in
/// parallel. Dropping the queue lets workers exit after their queued jobs.
pub struct JobQueue {
    shared: Arc<Shared>,
    workers: Mutex<HashMap<String, Sender<Job>>>,
    next_id: AtomicU64,
}

impl JobQueue {
    pub fn new(backend: Arc<dyn FileOpBackend>) -> Self {
        JobQueue {
            shared: Arc::new(Shared { backend, subscribers: Mutex::new(Vec::new()), tokens: Mutex::new(HashMap::new()), results: Mutex::new(HashMap::new()) }),
            workers: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
        }
    }

    /// Where job `id` put each source (once, after it ended).
    pub fn take_results(&self, id: u64) -> Vec<(PathBuf, PathBuf)> {
        lock(&self.shared.results).remove(&id).unwrap_or_default()
    }

    pub fn submit(&self, op: Op) -> u64 {
        let id = self.next_id.fetch_add(1, AtomicOrdering::Relaxed);
        let cancel = CancelToken::new();
        lock(&self.shared.tokens).insert(id, cancel.clone());
        let key = op_volume(&op);
        let mut job = Job { id, op, cancel };
        let mut workers = lock(&self.workers);
        // retry once if a worker vanished (thread could not be spawned / died)
        for _ in 0..2 {
            let tx = workers.entry(key.clone()).or_insert_with(|| self.spawn_worker(&key));
            match tx.send(job) {
                Ok(()) => return id,
                Err(e) => {
                    job = e.into_inner();
                    workers.remove(&key);
                }
            }
        }
        drop(workers);
        lock(&self.shared.tokens).remove(&id);
        self.shared.emit(JobEvent::Failed {
            id,
            error: "Nie można uruchomić operacji w tle".into(),
            affected_dirs: Vec::new(),
        });
        id
    }

    fn spawn_worker(&self, key: &str) -> Sender<Job> {
        let (tx, rx) = crossbeam_channel::unbounded::<Job>();
        let shared = self.shared.clone();
        // if spawning fails, rx is dropped and the send in `submit` fails
        let _ = std::thread::Builder::new().name(format!("ek-jobs {key}")).spawn(move || {
            for job in rx {
                shared.run_job(job);
            }
        });
        tx
    }

    /// Request cancellation; a queued job is skipped, a running one stops at
    /// its next check. Unknown or finished ids are ignored.
    pub fn cancel(&self, id: u64) {
        if let Some(t) = lock(&self.shared.tokens).get(&id) {
            t.cancel();
        }
    }

    /// Pause or resume a job (it stops at its next step, between chunks or files).
    pub fn set_paused(&self, id: u64, paused: bool) {
        if let Some(t) = lock(&self.shared.tokens).get(&id) {
            if paused { t.pause() } else { t.resume() }
        }
    }

    /// New event stream. Each subscriber gets every event emitted after it
    /// subscribed.
    pub fn subscribe(&self) -> Receiver<JobEvent> {
        let (tx, rx) = crossbeam_channel::unbounded();
        lock(&self.shared.subscribers).push(tx);
        rx
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    fn op(kind: OpKind, sources: &[&Path], dest: Option<&Path>) -> Op {
        Op { kind, sources: sources.iter().map(|p| p.to_path_buf()).collect(), dest: dest.map(Path::to_path_buf) }
    }
    fn run(o: &Op) -> Result<u64, String> {
        let mut sum = 0;
        StdBackend.run(o, &CancelToken::new(), &mut |n, _| sum += n).map(|_| sum)
    }
    fn names_in(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }
    /// Collects events until a terminal one for `id`.
    fn wait_end(rx: &Receiver<JobEvent>, id: u64) -> Vec<JobEvent> {
        let mut out = Vec::new();
        loop {
            let ev = rx.recv_timeout(Duration::from_secs(10)).expect("job event");
            let done = matches!(&ev,
                JobEvent::Finished { id: i, .. } | JobEvent::Failed { id: i, .. } | JobEvent::Cancelled { id: i } if *i == id);
            out.push(ev);
            if done {
                return out;
            }
        }
    }

    #[test]
    fn rename_to_existing_fails_and_keeps_files() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a.txt");
        fs::write(&a, b"AAA").unwrap();
        fs::write(d.path().join("b.txt"), b"BBB").unwrap();
        let r = run(&op(OpKind::Rename { new_name: "b.txt".into() }, &[&a], None));
        assert!(r.is_err());
        let r2 = run(&op(OpKind::Rename { new_name: "x<y".into() }, &[&a], None));
        assert!(r2.unwrap_err().contains("„<”"));
        let r3 = run(&op(OpKind::Rename { new_name: "CON".into() }, &[&a], None));
        assert!(r3.is_err());
        assert_eq!(names_in(d.path()), ["a.txt", "b.txt"]);
        assert_eq!(fs::read(&a).unwrap(), b"AAA");
        assert_eq!(fs::read(d.path().join("b.txt")).unwrap(), b"BBB");
        // a valid rename works
        run(&op(OpKind::Rename { new_name: "c.txt".into() }, &[&a], None)).unwrap();
        assert_eq!(names_in(d.path()), ["b.txt", "c.txt"]);
    }

    #[test]
    fn new_folder_validates_and_refuses_existing() {
        let d = tempfile::tempdir().unwrap();
        let o = op(OpKind::NewFolder { name: "Nowy folder".into() }, &[], Some(d.path()));
        run(&o).unwrap();
        assert!(d.path().join("Nowy folder").is_dir());
        assert!(run(&o).is_err());
        assert!(run(&op(OpKind::NewFolder { name: "nul".into() }, &[], Some(d.path()))).is_err());
        assert_eq!(names_in(d.path()), ["Nowy folder"]);
    }

    #[test]
    fn copy_dir_recursive_with_progress() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("src");
        fs::create_dir_all(src.join("sub/deeper")).unwrap();
        fs::write(src.join("a.bin"), vec![1u8; 3_000_000]).unwrap();
        fs::write(src.join("sub/b.txt"), b"hello").unwrap();
        fs::write(src.join("sub/deeper/c.txt"), b"").unwrap();
        let dst = d.path().join("dst");
        fs::create_dir(&dst).unwrap();
        let sum = run(&op(OpKind::Copy, &[&src], Some(&dst))).unwrap();
        assert_eq!(sum, 3_000_005);
        assert_eq!(fs::read(dst.join("src/a.bin")).unwrap().len(), 3_000_000);
        assert_eq!(fs::read(dst.join("src/sub/b.txt")).unwrap(), b"hello");
        assert!(dst.join("src/sub/deeper/c.txt").is_file());
        assert_eq!(names_in(&dst), ["src"]);
        // copying again auto-renames instead of overwriting (v1 policy)
        run(&op(OpKind::Copy, &[&src], Some(&dst))).unwrap();
        assert_eq!(names_in(&dst), ["src", "src (2)"]);
        // paste into the same folder
        let a = src.join("a.bin");
        run(&op(OpKind::Copy, &[&a], Some(&src))).unwrap();
        assert!(src.join("a (2).bin").is_file());
        // copying a folder into itself is refused
        assert!(run(&op(OpKind::Copy, &[&src], Some(&src.join("sub")))).is_err());
    }

    #[test]
    fn move_same_volume_is_rename() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("plik.txt");
        fs::write(&f, b"x").unwrap();
        let dst = d.path().join("dst");
        fs::create_dir(&dst).unwrap();
        #[cfg(unix)]
        let ino = std::os::unix::fs::MetadataExt::ino(&fs::metadata(&f).unwrap());
        run(&op(OpKind::Move, &[&f], Some(&dst))).unwrap();
        assert!(!f.exists());
        let moved = dst.join("plik.txt");
        assert_eq!(fs::read(&moved).unwrap(), b"x");
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::MetadataExt::ino(&fs::metadata(&moved).unwrap()), ino);
        // moving within the same folder is a no-op, not a duplicate
        run(&op(OpKind::Move, &[&moved], Some(&dst))).unwrap();
        assert_eq!(names_in(&dst), ["plik.txt"]);
    }

    #[test]
    fn delete_permanent_and_recycle() {
        let d = tempfile::tempdir().unwrap();
        let sub = d.path().join("sub");
        fs::create_dir_all(sub.join("x")).unwrap();
        fs::write(sub.join("x/f"), b"1").unwrap();
        let f = d.path().join("f.txt");
        fs::write(&f, b"1").unwrap();
        // StdBackend has no Recycle Bin: refuse, touch nothing
        assert!(run(&op(OpKind::Recycle, &[&f], None)).is_err());
        assert!(f.exists());
        run(&op(OpKind::DeletePermanent, &[&sub, &f], None)).unwrap();
        assert!(names_in(d.path()).is_empty());
        // stale path: error, no panic
        assert!(run(&op(OpKind::DeletePermanent, &[&f], None)).is_err());
    }

    /// Delegates to StdBackend but cancels the job at its first progress tick,
    /// making the mid-copy cancel deterministic.
    struct CancelOnFirstProgress;
    impl FileOpBackend for CancelOnFirstProgress {
        fn run(&self, op: &Op, cancel: &CancelToken, progress: &mut dyn FnMut(u64, &Path)) -> Result<(), String> {
            StdBackend.run(op, cancel, &mut |n, p| {
                progress(n, p);
                cancel.cancel();
            })
        }
    }

    #[test]
    fn cancel_mid_copy() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("big.bin");
        fs::write(&src, vec![7u8; 4 * 1024 * 1024]).unwrap();
        let dir_src = d.path().join("tree");
        fs::create_dir(&dir_src).unwrap();
        fs::write(dir_src.join("one"), vec![1u8; 2 * 1024 * 1024]).unwrap();
        fs::write(dir_src.join("two"), vec![2u8; 2 * 1024 * 1024]).unwrap();
        let dst = d.path().join("dst");
        fs::create_dir(&dst).unwrap();

        let q = JobQueue::new(Arc::new(CancelOnFirstProgress));
        let rx = q.subscribe();
        let id = q.submit(op(OpKind::Copy, &[&src], Some(&dst)));
        let evs = wait_end(&rx, id);
        assert!(matches!(evs[0], JobEvent::Started { id: i, total_bytes: Some(n) } if i == id && n == 4 * 1024 * 1024));
        assert!(evs.iter().any(|e| matches!(e, JobEvent::Progress { .. })));
        assert_eq!(evs.last(), Some(&JobEvent::Cancelled { id }));
        assert!(names_in(&dst).is_empty(), "left: {:?}", names_in(&dst));

        let id = q.submit(op(OpKind::Copy, &[&dir_src], Some(&dst)));
        assert_eq!(wait_end(&rx, id).last(), Some(&JobEvent::Cancelled { id }));
        assert!(names_in(&dst).is_empty(), "left: {:?}", names_in(&dst));
        assert_eq!(fs::read(&src).unwrap().len(), 4 * 1024 * 1024);
    }

    #[test]
    fn affected_dirs_reported() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a");
        let b = d.path().join("b");
        fs::create_dir(&a).unwrap();
        fs::create_dir(&b).unwrap();
        fs::write(a.join("f.txt"), b"12345").unwrap();
        let q = JobQueue::new(Arc::new(StdBackend));
        let rx = q.subscribe();
        let id = q.submit(op(OpKind::Move, &[&a.join("f.txt")], Some(&b)));
        match wait_end(&rx, id).last() {
            Some(JobEvent::Finished { affected_dirs, .. }) => assert_eq!(affected_dirs, &[a.clone(), b.clone()]),
            other => panic!("{other:?}"),
        }
        assert!(b.join("f.txt").is_file());
        // failures report affected dirs too
        let id = q.submit(op(OpKind::Rename { new_name: "a".into() }, &[&b], None));
        match wait_end(&rx, id).last() {
            Some(JobEvent::Failed { affected_dirs, error, .. }) => {
                assert_eq!(affected_dirs, &[d.path().to_path_buf()]);
                assert!(!error.is_empty());
            }
            other => panic!("{other:?}"),
        }
    }

    /// Blocks until cancelled; tracks how many jobs run at once.
    struct Blocking {
        running: AtomicUsize,
        max: AtomicUsize,
    }
    impl FileOpBackend for Blocking {
        fn run(&self, _op: &Op, cancel: &CancelToken, _p: &mut dyn FnMut(u64, &Path)) -> Result<(), String> {
            let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
            self.max.fetch_max(now, Ordering::SeqCst);
            for _ in 0..40 {
                if cancel.is_cancelled() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            self.running.fetch_sub(1, Ordering::SeqCst);
            if cancel.is_cancelled() { Err("anulowano".into()) } else { Ok(()) }
        }
    }

    #[test]
    fn queue_cancel_and_per_volume_serialization() {
        let be = Arc::new(Blocking { running: AtomicUsize::new(0), max: AtomicUsize::new(0) });
        let q = JobQueue::new(be.clone());
        let rx = q.subscribe();
        let dst = Path::new("/vol/dst");
        let j1 = q.submit(op(OpKind::Copy, &[Path::new("/x/1")], Some(dst)));
        let j2 = q.submit(op(OpKind::Copy, &[Path::new("/x/2")], Some(dst)));
        let j3 = q.submit(op(OpKind::Copy, &[Path::new("/x/3")], Some(dst)));
        q.cancel(j3); // cancelled while still queued: never runs
        q.cancel(j1);
        let mut ends = std::collections::HashMap::new();
        while ends.len() < 3 {
            match rx.recv_timeout(Duration::from_secs(10)).expect("event") {
                JobEvent::Finished { id, .. } => drop(ends.insert(id, "finished")),
                JobEvent::Cancelled { id } => drop(ends.insert(id, "cancelled")),
                JobEvent::Failed { id, .. } => drop(ends.insert(id, "failed")),
                _ => {}
            }
        }
        assert_eq!(ends[&j1], "cancelled");
        assert_eq!(ends[&j2], "finished");
        assert_eq!(ends[&j3], "cancelled");
        assert_eq!(be.max.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn volume_keys() {
        assert_eq!(volume_key(Path::new(r"C:\Users\x")), "C:");
        assert_eq!(volume_key(Path::new(r"d:\")), "D:");
        assert_eq!(volume_key(Path::new(r"\\?\C:\very\long")), "C:");
        assert_eq!(volume_key(Path::new(r"\\Server\Share\dir\f")), r"\\server\share");
        assert_eq!(volume_key(Path::new(r"\\?\UNC\server\share\dir")), r"\\server\share");
        assert_eq!(volume_key(Path::new(r"\\server\share")), r"\\server\share");
        assert_eq!(volume_key(Path::new("/home/x")), "/");
        assert_eq!(volume_key(Path::new("relative")), "/");
    }
}
