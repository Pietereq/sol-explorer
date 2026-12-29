//! File operations (copy, move, delete, rename, new folder) run as background
//! jobs. Jobs targeting the same volume run one at a time; different volumes
//! run in parallel. The UI only sees `JobEvent`s.
use crate::cancel::CancelToken;
use crate::names::{unique_name, validate_name};
use crate::undo::{Step, steps_for};
use crossbeam_channel::{Receiver, Sender};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering as AtomicOrdering};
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
    /// Copy or move over items of the same name in `dest`. The new item is made
    /// ready next to the old one first; only then does the old one go to the
    /// Recycle Bin, so a failure or cancel leaves the old item in place.
    Replace { moving: bool },
    /// Put a `.lnk` shortcut to each source into `dest`.
    Shortcut,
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
    /// `issues`: what was left out and why (the job as a whole still succeeded).
    Finished { id: u64, affected_dirs: Vec<PathBuf>, issues: Vec<String> },
    Failed { id: u64, error: String, affected_dirs: Vec<PathBuf>, issues: Vec<String> },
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
            OpKind::Copy | OpKind::Replace { moving: false } => Some(op.sources.iter().map(|s| tree_size(s, cancel)).sum()),
            // A move within one volume copies nothing.
            OpKind::Replace { moving: true } => {
                let to = op.dest.as_deref().map(volume_key);
                let other = |s: &&PathBuf| Some(volume_key(s)) != to;
                Some(op.sources.iter().filter(other).map(|s| tree_size(s, cancel)).sum())
            }
            _ => None,
        }
    }
}

/// Dirs whose listing changes when `op` succeeds (or partly succeeds), in
/// order, deduplicated: source parents first, then the destination.
pub fn affected_dirs(op: &Op) -> Vec<PathBuf> {
    let parents = || op.sources.iter().filter_map(|s| s.parent()).map(Path::to_path_buf);
    let mut v: Vec<PathBuf> = match op.kind {
        OpKind::Copy | OpKind::NewFolder { .. } | OpKind::Shortcut | OpKind::Replace { moving: false } => op.dest.iter().cloned().collect(),
        OpKind::Move | OpKind::Replace { moving: true } => parents().chain(op.dest.iter().cloned()).collect(),
        OpKind::Recycle | OpKind::DeletePermanent | OpKind::Rename { .. } | OpKind::RemoveEmptyDirs => parents().collect(),
    };
    let mut seen = std::collections::HashSet::new();
    v.retain(|p| seen.insert(p.clone()));
    v
}

fn cancelled() -> String {
    crate::tr("Anulowano", "Cancelled").into()
}

thread_local! {
    static RESULTS: std::cell::RefCell<Vec<(PathBuf, PathBuf)>> = const { std::cell::RefCell::new(Vec::new()) };
    static STEPS: std::cell::RefCell<Vec<Step>> = const { std::cell::RefCell::new(Vec::new()) };
    static ISSUES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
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

/// One item an operation could not deal with (for the report after the job).
pub fn record_issue(text: String) {
    ISSUES.with(|r| r.borrow_mut().push(text));
}

pub fn take_issues() -> Vec<String> {
    ISSUES.with(|r| std::mem::take(&mut *r.borrow_mut()))
}

/// Undo steps for an operation of this `kind` that just ran on this thread.
pub fn take_steps(kind: &OpKind) -> Vec<Step> {
    let mut steps = STEPS.with(|r| std::mem::take(&mut *r.borrow_mut()));
    steps.extend(steps_for(kind, &take_results()));
    steps
}

/// "Check copies": every copied file is read back and compared with the original.
static VERIFY: AtomicBool = AtomicBool::new(false);

pub fn set_verify(on: bool) {
    VERIFY.store(on, AtomicOrdering::Relaxed);
}

pub fn verify_on() -> bool {
    VERIFY.load(AtomicOrdering::Relaxed)
}

/// Rename that never replaces an existing item, not even one that appeared a moment ago.
pub(crate) fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVE_FILE_FLAGS};
        let (a, b) = (wide(from), wide(to));
        unsafe { MoveFileExW(windows::core::PCWSTR(a.as_ptr()), windows::core::PCWSTR(b.as_ptr()), MOVE_FILE_FLAGS(0)) }.map_err(os_error)
    }
    #[cfg(not(windows))]
    {
        if std::fs::symlink_metadata(to).is_ok() && !same_file(from, to, "", "") {
            return Err(std::io::ErrorKind::AlreadyExists.into());
        }
        std::fs::rename(from, to)
    }
}

#[cfg(windows)]
fn wide(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    crate::long_path(p).as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

/// The plain Win32 code inside an HRESULT, so `std::io` words the message.
#[cfg(windows)]
fn os_error(e: windows::core::Error) -> std::io::Error {
    std::io::Error::from_raw_os_error(e.code().0 & 0xFFFF)
}

/// Move a file or tree to the free name `to`, copying when it is on another volume.
pub(crate) fn move_any(from: &Path, to: &Path) -> Result<(), String> {
    move_with(from, to, &CancelToken::new(), &mut |_, _| {})
}

fn move_with(from: &Path, to: &Path, cancel: &CancelToken, progress: &mut dyn FnMut(u64, &Path)) -> Result<(), String> {
    match rename_new(from, to) {
        Ok(()) => {
            progress(0, from);
            Ok(())
        }
        Err(e) if is_cross_device(&e) => {
            copy_into_place(from, to, cancel, progress)?;
            remove_any(from).map_err(|e| io_msg(crate::tr("Skopiowano, ale nie można usunąć oryginału", "Copied, but the original could not be removed"), from, e))
        }
        Err(e) => Err(io_msg(crate::tr("Nie można przenieść", "Could not move"), from, e)),
    }
}

/// Do `f` for every source; one that fails does not stop the others.
fn each(op: &Op, cancel: &CancelToken, mut f: impl FnMut(&Path) -> Result<(), String>) -> Result<(), String> {
    let mut first = None;
    for src in &op.sources {
        check(cancel)?;
        if let Err(e) = f(src) {
            if cancel.is_cancelled() {
                return Err(e);
            }
            record_issue(e.clone());
            first.get_or_insert(e);
        }
    }
    first.map_or(Ok(()), Err)
}

/// Carries out [`OpKind::Replace`]. `recycle` puts items into the Recycle Bin and
/// returns (item, its place in the bin) pairs, or an error when some stayed.
pub fn replace(
    op: &Op,
    moving: bool,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(u64, &Path),
    recycle: &mut dyn FnMut(Vec<PathBuf>) -> (Vec<(PathBuf, PathBuf)>, Result<(), String>),
) -> Result<(), String> {
    struct Staged {
        src: PathBuf,
        tmp: PathBuf,
        target: PathBuf,
        renamed: bool,
    }
    fn discard(s: &Staged) {
        if s.renamed {
            let _ = rename_new(&s.tmp, &s.src);
        } else {
            let _ = remove_any(&s.tmp);
        }
    }
    let dest = need_dest(op)?;
    let mut staged: Vec<Staged> = Vec::new();
    // 1. Everything new is made ready beside the old items.
    let ready = each(op, cancel, |src| {
        refuse_into_itself(src, dest)?;
        let target = dest.join(file_name(src)?);
        let tmp = part_path(&target);
        let renamed = moving
            && match rename_new(src, &tmp) {
                Ok(()) => true,
                Err(e) if is_cross_device(&e) => false,
                Err(e) => return Err(io_msg(crate::tr("Nie można przenieść", "Could not move"), src, e)),
            };
        if !renamed {
            copy_checked(src, &tmp, cancel, progress)?;
        }
        staged.push(Staged { src: src.to_path_buf(), tmp, target, renamed });
        Ok(())
    });
    if cancel.is_cancelled() {
        staged.iter().for_each(discard);
        return Err(cancelled());
    }
    if staged.is_empty() {
        return ready;
    }
    // 2. The old items go to the Recycle Bin.
    let (binned, recycled) = recycle(staged.iter().map(|s| s.target.clone()).filter(|t| std::fs::symlink_metadata(t).is_ok()).collect());
    let key = |p: &Path| p.to_string_lossy().to_lowercase();
    let binned: HashMap<String, PathBuf> = binned.into_iter().map(|(old, bin)| (key(&old), bin)).collect();
    // 3. The new ones take their names.
    let mut first = ready.err();
    for s in &staged {
        let placed = if std::fs::symlink_metadata(&s.target).is_ok() {
            let why = recycled.as_ref().err().cloned().unwrap_or_default();
            let t = s.target.display();
            Err(crate::trf!("Nie zastąpiono „{t}”: {why}", "“{t}” was not replaced: {why}"))
        } else {
            rename_new(&s.tmp, &s.target).map_err(|e| io_msg(crate::tr("Nie można zapisać", "Could not write"), &s.target, e))
        };
        if let Err(e) = placed {
            discard(s);
            record_issue(e.clone());
            first.get_or_insert(e);
            continue;
        }
        let bin = binned.get(&key(&s.target));
        STEPS.with(|st| {
            let mut st = st.borrow_mut();
            // Without the old item, undoing a copy would leave nothing at all.
            if let Some(bin) = bin {
                st.push(Step::Move { now: bin.clone(), before: s.target.clone() });
            }
            if moving {
                st.push(Step::Move { now: s.target.clone(), before: s.src.clone() });
            } else if bin.is_some() {
                st.push(Step::Recycle(s.target.clone()));
            }
        });
        if moving && !s.renamed {
            if let Err(e) = remove_any(&s.src) {
                let e = io_msg(crate::tr("Skopiowano, ale nie można usunąć oryginału", "Copied, but the original could not be removed"), &s.src, e);
                record_issue(e.clone());
                first.get_or_insert(e);
            }
        }
        progress(0, &s.src);
    }
    first.map_or(Ok(()), Err)
}
/// Buffer for reading files in pieces.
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
                each(op, cancel, |src| {
                    let name = file_name(src)?;
                    refuse_into_itself(src, dest)?;
                    let target = dest.join(unique_name(dest, &name));
                    copy_into_place(src, &target, cancel, progress)?;
                    record_result(src, &target);
                    Ok(())
                })
            }
            OpKind::Move => {
                let dest = need_dest(op)?;
                each(op, cancel, |src| {
                    let name = file_name(src)?;
                    std::fs::symlink_metadata(src).map_err(|e| io_msg(not_found(), src, e))?;
                    if src.parent() == Some(dest) {
                        return Ok(()); // moving into its own folder: nothing to do
                    }
                    refuse_into_itself(src, dest)?;
                    let target = dest.join(unique_name(dest, &name));
                    move_with(src, &target, cancel, progress)?;
                    record_result(src, &target);
                    Ok(())
                })
            }
            OpKind::Replace { moving } => replace(op, *moving, cancel, progress, &mut |_| (Vec::new(), Err(no_bin()))),
            OpKind::Shortcut => Err(crate::tr("Skróty działają tylko w systemie Windows", "Shortcuts only work on Windows").into()),
            OpKind::RemoveEmptyDirs => {
                for src in &op.sources {
                    // Plain remove_dir: refuses a folder that still has anything in it.
                    let _ = std::fs::remove_dir(src);
                }
                Ok(())
            }
            OpKind::Recycle => Err(no_bin()),
            OpKind::DeletePermanent => each(op, cancel, |src| {
                remove_any(src).map_err(|e| io_msg(crate::tr("Nie można usunąć", "Could not delete"), src, e))?;
                progress(0, src);
                Ok(())
            }),
            OpKind::Rename { new_name } => {
                let [src] = op.sources.as_slice() else {
                    return Err(crate::tr("Zmiana nazwy wymaga dokładnie jednego elementu", "Renaming needs exactly one item").into());
                };
                validate_name(new_name).map_err(|e| e.to_string())?;
                let old = file_name(src)?;
                if old == *new_name {
                    return Ok(());
                }
                let parent = src.parent().ok_or_else(|| crate::trf!("Nie można zmienić nazwy „{}”", "Cannot rename “{}”", src.display()))?;
                let target = parent.join(new_name);
                std::fs::symlink_metadata(src).map_err(|e| io_msg(crate::tr("Nie znaleziono", "Not found:"), src, e))?;
                if std::fs::symlink_metadata(&target).is_ok() && !same_file(src, &target, &old, new_name) {
                    return Err(crate::trf!("Element o nazwie „{new_name}” już istnieje", "An item named “{new_name}” already exists"));
                }
                rename_new(src, &target).map_err(|e| io_msg(crate::tr("Nie można zmienić nazwy", "Cannot rename"), src, e))?;
                record_result(src, &target);
                progress(0, &target);
                Ok(())
            }
            OpKind::NewFolder { name } => {
                let dest = need_dest(op)?;
                validate_name(name).map_err(|e| e.to_string())?;
                let target = dest.join(name);
                std::fs::create_dir(&target).map_err(|e| match e.kind() {
                    std::io::ErrorKind::AlreadyExists => crate::trf!("Element o nazwie „{name}” już istnieje", "An item named “{name}” already exists"),
                    _ => io_msg(crate::tr("Nie można utworzyć folderu", "Cannot create the folder"), &target, e),
                })?;
                record_result(dest, &target);
                progress(0, &target);
                Ok(())
            }
        }
    }
}

fn no_bin() -> String {
    crate::tr("Kosz nie jest tu dostępny — użyj trwałego usuwania", "The Recycle Bin is not available here — delete permanently instead").into()
}

fn not_found() -> &'static str {
    crate::tr("Nie znaleziono", "Not found")
}

fn check(cancel: &CancelToken) -> Result<(), String> {
    if cancel.checkpoint() { Err(cancelled()) } else { Ok(()) }
}

fn need_dest(op: &Op) -> Result<&Path, String> {
    op.dest.as_deref().ok_or_else(|| crate::tr("Brak folderu docelowego", "There is no destination folder").to_string())
}

fn file_name(p: &Path) -> Result<String, String> {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).ok_or_else(|| crate::trf!("Nieprawidłowa ścieżka „{}”", "Invalid path “{}”", p.display()))
}

fn io_msg(what: &str, p: &Path, e: std::io::Error) -> String {
    crate::trf!("{what} „{}”: {e}", "{what} “{}”: {e}", p.display())
}

fn refuse_into_itself(src: &Path, dest: &Path) -> Result<(), String> {
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let is_dir = std::fs::symlink_metadata(src).map(|m| m.is_dir()).unwrap_or(false);
    if is_dir && canon(dest).starts_with(canon(src)) {
        return Err(crate::trf!("Nie można umieścić folderu „{}” w nim samym", "Cannot put the folder “{}” inside itself", src.display()));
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
    // Shortened so that a very long name still has room for the ending.
    let name: String = target.file_name().map(|n| n.to_string_lossy().chars().take(100).collect()).unwrap_or_default();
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
) -> Result<(), String> {
    let tmp = part_path(target);
    let r = copy_checked(src, &tmp, cancel, progress)
        .and_then(|()| rename_new(&tmp, target).map_err(|e| io_msg(crate::tr("Nie można zapisać", "Cannot write"), target, e)));
    if r.is_err() {
        let _ = remove_any(&tmp);
    }
    r
}

/// Copy to the temporary place `tmp` and, when asked for, compare the result with
/// the original. Leaves nothing behind on failure.
fn copy_checked(src: &Path, tmp: &Path, cancel: &CancelToken, progress: &mut dyn FnMut(u64, &Path)) -> Result<(), String> {
    let r = copy_tree(src, tmp, cancel, progress).and_then(|()| if verify_on() { same_content(src, tmp, cancel) } else { Ok(()) });
    if r.is_err() {
        let _ = remove_any(tmp);
    }
    r
}

/// Compare a copy with its original, byte by byte (links are not followed).
fn same_content(src: &Path, copy: &Path, cancel: &CancelToken) -> Result<(), String> {
    use std::io::Read;
    let cannot = |p: &Path, e| io_msg(crate::tr("Nie można sprawdzić kopii", "Could not check the copy"), p, e);
    let mut stack = vec![(src.to_path_buf(), copy.to_path_buf())];
    let (mut a, mut b) = (vec![0u8; CHUNK], vec![0u8; CHUNK]);
    while let Some((s, c)) = stack.pop() {
        check(cancel)?;
        let m = std::fs::symlink_metadata(&s).map_err(|e| cannot(&s, e))?;
        if m.is_dir() {
            for ent in std::fs::read_dir(&s).map_err(|e| cannot(&s, e))? {
                let ent = ent.map_err(|e| cannot(&s, e))?;
                stack.push((ent.path(), c.join(ent.file_name())));
            }
        } else if m.is_file() {
            let mut fs = std::fs::File::open(&s).map_err(|e| cannot(&s, e))?;
            let mut fc = std::fs::File::open(&c).map_err(|e| cannot(&c, e))?;
            let differs = || {
                let p = s.display();
                crate::trf!("Kopia „{p}” różni się od oryginału i została odrzucona", "The copy of “{p}” differs from the original and was discarded")
            };
            if m.len() != fc.metadata().map_err(|e| cannot(&c, e))?.len() {
                return Err(differs());
            }
            loop {
                check(cancel)?;
                let n = fs.read(&mut a).map_err(|e| cannot(&s, e))?;
                if n == 0 {
                    break;
                }
                fc.read_exact(&mut b[..n]).map_err(|e| cannot(&c, e))?;
                if a[..n] != b[..n] {
                    return Err(differs());
                }
            }
        }
    }
    Ok(())
}

fn copy_tree(
    src: &Path,
    dst: &Path,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(u64, &Path),
) -> Result<(), String> {
    let m = std::fs::symlink_metadata(src).map_err(|e| io_msg(crate::tr("Nie znaleziono", "Not found:"), src, e))?;
    if !m.is_dir() {
        return copy_leaf(src, dst, &m, cancel, progress);
    }
    // iterative walk: deep trees can't overflow the stack; links never followed
    let mut stack = vec![(src.to_path_buf(), dst.to_path_buf())];
    while let Some((s, d)) = stack.pop() {
        check(cancel)?;
        std::fs::create_dir(&d).map_err(|e| io_msg(crate::tr("Nie można utworzyć folderu", "Cannot create the folder"), &d, e))?;
        let rd = std::fs::read_dir(&s).map_err(|e| io_msg(crate::tr("Brak dostępu do", "No access to"), &s, e))?;
        for ent in rd {
            check(cancel)?;
            let ent = ent.map_err(|e| io_msg(crate::tr("Błąd odczytu", "Cannot read"), &s, e))?;
            let (sp, dp) = (ent.path(), d.join(ent.file_name()));
            let em = std::fs::symlink_metadata(&sp).map_err(|e| io_msg(crate::tr("Nie znaleziono", "Not found:"), &sp, e))?;
            if em.is_dir() {
                stack.push((sp, dp));
            } else {
                copy_leaf(&sp, &dp, &em, cancel, progress)?;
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
) -> Result<(), String> {
    if m.file_type().is_symlink() {
        return copy_link(src, dst);
    }
    #[cfg(windows)]
    return copy_file_ex(src, dst, cancel, progress);
    #[cfg(not(windows))]
    {
        use std::io::{Read, Write};
        let mut buf = vec![0u8; CHUNK];
        let mut r = std::fs::File::open(src).map_err(|e| io_msg(crate::tr("Nie można otworzyć", "Cannot open"), src, e))?;
        let mut w = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dst)
            .map_err(|e| io_msg(crate::tr("Nie można utworzyć", "Cannot create"), dst, e))?;
        loop {
            check(cancel)?;
            let n = match r.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(io_msg(crate::tr("Błąd odczytu", "Cannot read"), src, e)),
            };
            w.write_all(&buf[..n]).map_err(|e| io_msg(crate::tr("Błąd zapisu", "Cannot write"), dst, e))?;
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
}

/// `CopyFileExW`: keeps dates, attributes and alternate streams (the "downloaded
/// from the internet" mark among them), and can be paused and cancelled.
#[cfg(windows)]
fn copy_file_ex(src: &Path, dst: &Path, cancel: &CancelToken, progress: &mut dyn FnMut(u64, &Path)) -> Result<(), String> {
    use std::ffi::c_void;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        COPYPROGRESSROUTINE_PROGRESS, COPY_FILE_ALLOW_DECRYPTED_DESTINATION, COPY_FILE_FAIL_IF_EXISTS, CopyFileExW,
        LPPROGRESS_ROUTINE_CALLBACK_REASON, PROGRESS_CANCEL, PROGRESS_CONTINUE,
    };
    use windows::core::PCWSTR;
    struct Ctx<'a, 'b> {
        src: &'a Path,
        cancel: &'a CancelToken,
        progress: &'a mut (dyn FnMut(u64, &Path) + 'b),
        done: i64,
    }
    unsafe extern "system" fn step(
        _total: i64,
        done: i64,
        _stream: i64,
        _stream_done: i64,
        _n: u32,
        _why: LPPROGRESS_ROUTINE_CALLBACK_REASON,
        _from: HANDLE,
        _to: HANDLE,
        data: *const c_void,
    ) -> COPYPROGRESSROUTINE_PROGRESS {
        // SAFETY: `data` is the `Ctx` below, alive and unshared for the whole CopyFileExW call.
        let ctx = unsafe { &mut *(data as *mut Ctx) };
        if ctx.cancel.checkpoint() {
            return PROGRESS_CANCEL;
        }
        if done > ctx.done {
            (ctx.progress)((done - ctx.done) as u64, ctx.src);
            ctx.done = done;
        }
        PROGRESS_CONTINUE
    }
    let (a, b) = (wide(src), wide(dst));
    let mut ctx = Ctx { src, cancel, progress, done: 0 };
    let r = unsafe {
        CopyFileExW(
            PCWSTR(a.as_ptr()),
            PCWSTR(b.as_ptr()),
            Some(step),
            Some(&mut ctx as *mut Ctx as *const c_void),
            None,
            COPY_FILE_FAIL_IF_EXISTS | COPY_FILE_ALLOW_DECRYPTED_DESTINATION,
        )
    };
    match r {
        Ok(()) => Ok(()),
        Err(_) if cancel.is_cancelled() => Err(cancelled()),
        Err(e) => Err(io_msg(crate::tr("Nie można skopiować", "Cannot copy"), src, os_error(e))),
    }
}

fn copy_link(src: &Path, dst: &Path) -> Result<(), String> {
    let to = std::fs::read_link(src).map_err(|e| io_msg(crate::tr("Nie można odczytać dowiązania", "Cannot read the link"), src, e))?;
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
    r.map_err(|e| io_msg(crate::tr("Nie można skopiować dowiązania", "Cannot copy the link"), src, e))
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
    ops: Vec<Op>,
    issues: Vec<String>,
    cancel: CancelToken,
}

struct Shared {
    backend: Arc<dyn FileOpBackend>,
    subscribers: Mutex<Vec<Sender<JobEvent>>>,
    tokens: Mutex<HashMap<u64, CancelToken>>,
    steps: Mutex<HashMap<u64, Vec<Step>>>,
}

impl Shared {
    fn emit(&self, ev: JobEvent) {
        let mut subs = lock(&self.subscribers);
        subs.retain(|tx| tx.send(ev.clone()).is_ok());
    }

    fn run_job(&self, job: Job) {
        let Job { id, ops, mut issues, cancel } = job;
        if cancel.is_cancelled() {
            lock(&self.tokens).remove(&id);
            self.emit(JobEvent::Cancelled { id });
            return;
        }
        let sizes: Vec<Option<u64>> = ops.iter().map(|op| self.backend.estimate(op, &cancel)).collect();
        let total_bytes = sizes.iter().any(Option::is_some).then(|| sizes.iter().flatten().sum());
        self.emit(JobEvent::Started { id, total_bytes });
        let mut done = 0u64;
        let mut last_emit: Option<Instant> = None;
        // nothing left over from an earlier job on this worker
        take_steps(&OpKind::RemoveEmptyDirs);
        take_issues();
        let (mut steps, mut errors) = (Vec::new(), Vec::new());
        let mut dirs: Vec<PathBuf> = Vec::new();
        for op in &ops {
            // One part that fails does not stop the others; cancelling does.
            if cancel.checkpoint() {
                break;
            }
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.backend.run(op, &cancel, &mut |delta, current| {
                    done += delta;
                    if last_emit.is_none_or(|t| t.elapsed() >= PROGRESS_EVERY) {
                        last_emit = Some(Instant::now());
                        self.emit(JobEvent::Progress { id, done_bytes: done, current: current.to_path_buf() });
                    }
                })
            }))
            .unwrap_or_else(|_| Err(crate::tr("Błąd wewnętrzny operacji na plikach", "Internal error in the file operation").into()));
            steps.extend(take_steps(&op.kind));
            let found = take_issues();
            if let Err(e) = result {
                if found.is_empty() {
                    issues.push(e.clone());
                }
                errors.push(e);
            }
            issues.extend(found);
            dirs.extend(affected_dirs(op));
        }
        let mut seen = std::collections::HashSet::new();
        dirs.retain(|p| seen.insert(p.clone()));
        let ev = if cancel.is_cancelled() && (!errors.is_empty() || ops.len() > 1) {
            JobEvent::Cancelled { id }
        } else if let Some(error) = errors.into_iter().next() {
            JobEvent::Failed { id, error, affected_dirs: dirs, issues }
        } else {
            JobEvent::Finished { id, affected_dirs: dirs, issues }
        };
        lock(&self.tokens).remove(&id);
        if !steps.is_empty() {
            lock(&self.steps).insert(id, steps);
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
            shared: Arc::new(Shared { backend, subscribers: Mutex::new(Vec::new()), tokens: Mutex::new(HashMap::new()), steps: Mutex::new(HashMap::new()) }),
            workers: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
        }
    }

    /// How to undo job `id` (once, after it ended).
    pub fn take_steps(&self, id: u64) -> Vec<Step> {
        lock(&self.shared.steps).remove(&id).unwrap_or_default()
    }

    pub fn submit(&self, op: Op) -> u64 {
        self.submit_all(vec![op], Vec::new())
    }

    /// Several operations as one job, run in order on the first one's volume.
    /// `issues` (known beforehand) go into the job's report.
    pub fn submit_all(&self, ops: Vec<Op>, issues: Vec<String>) -> u64 {
        let id = self.next_id.fetch_add(1, AtomicOrdering::Relaxed);
        let cancel = CancelToken::new();
        lock(&self.shared.tokens).insert(id, cancel.clone());
        let key = ops.first().map(op_volume).unwrap_or_else(|| "/".into());
        let mut job = Job { id, ops, issues, cancel };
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
            error: crate::tr("Nie można uruchomić operacji w tle", "Cannot start a background operation").into(),
            affected_dirs: Vec::new(),
            issues: Vec::new(),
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

    /// `dir/new/f.txt` ("new") to be copied over `dir/old/f.txt` ("old").
    fn replace_fixture(moving: bool) -> (tempfile::TempDir, PathBuf, PathBuf, Op) {
        let d = tempfile::tempdir().unwrap();
        let (src, dst) = (d.path().join("new"), d.path().join("old"));
        fs::create_dir(&src).unwrap();
        fs::create_dir(&dst).unwrap();
        fs::write(src.join("f.txt"), "new").unwrap();
        fs::write(dst.join("f.txt"), "old").unwrap();
        let o = op(OpKind::Replace { moving }, &[&src.join("f.txt")], Some(&dst));
        (d, src.join("f.txt"), dst, o)
    }

    #[test]
    fn replace_puts_the_old_item_in_the_bin_only_when_the_new_one_is_ready() {
        for moving in [false, true] {
            let (d, src, dst, o) = replace_fixture(moving);
            let bin = d.path().join("$Recycle.Bin");
            replace(&o, moving, &CancelToken::new(), &mut |_, _| {}, &mut |paths| {
                assert_eq!(names_in(&dst), ["f.txt", "f.txt.ekpart"], "the new file is already here");
                fs::rename(&paths[0], &bin).unwrap();
                (vec![(paths[0].clone(), bin.clone())], Ok(()))
            })
            .unwrap();
            assert_eq!(fs::read_to_string(dst.join("f.txt")).unwrap(), "new");
            assert_eq!(names_in(&dst), ["f.txt"]);
            assert_eq!(src.exists(), !moving);
            // Undo brings the old one back.
            let steps = take_steps(&o.kind);
            let r = crate::undo::run(&steps, &mut |p| (vec![], fs::remove_file(&p[0]).map_err(|e| e.to_string())));
            assert!(r.errors.is_empty(), "{:?}", r.errors);
            assert_eq!(fs::read_to_string(dst.join("f.txt")).unwrap(), "old");
            assert_eq!(fs::read_to_string(&src).unwrap(), "new");
        }
    }

    #[test]
    fn replace_that_cannot_recycle_keeps_the_old_item() {
        for moving in [false, true] {
            let (_d, src, dst, o) = replace_fixture(moving);
            let r = replace(&o, moving, &CancelToken::new(), &mut |_, _| {}, &mut |_| (vec![], Err("nie ma Kosza".into())));
            assert!(r.unwrap_err().contains("nie ma Kosza"));
            assert_eq!(fs::read_to_string(dst.join("f.txt")).unwrap(), "old");
            assert_eq!(names_in(&dst), ["f.txt"]);
            assert_eq!(fs::read_to_string(&src).unwrap(), "new", "the source is back too");
            take_issues();
        }
    }

    #[test]
    fn replace_cancelled_or_failed_while_copying_never_touches_the_old_item() {
        let (_d, src, dst, o) = replace_fixture(false);
        let c = CancelToken::new();
        let r = replace(&o, false, &c, &mut |_, _| c.cancel(), &mut |_| panic!("nothing may be recycled"));
        assert!(r.is_err());
        assert_eq!(names_in(&dst), ["f.txt"]);
        // The source went away (unplugged drive, lost network share).
        fs::remove_file(&src).unwrap();
        assert!(replace(&o, false, &CancelToken::new(), &mut |_, _| {}, &mut |_| panic!("nothing may be recycled")).is_err());
        assert_eq!(fs::read_to_string(dst.join("f.txt")).unwrap(), "old");
        take_issues();
    }

    #[test]
    fn one_job_runs_all_parts_and_reports_what_failed() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, out) = (d.path().join("a"), d.path().join("b"), d.path().join("out"));
        fs::write(&a, "a").unwrap();
        fs::write(&b, "b").unwrap();
        fs::create_dir(&out).unwrap();
        let q = JobQueue::new(Arc::new(StdBackend));
        let rx = q.subscribe();
        let gone = d.path().join("gone");
        let id = q.submit_all(
            vec![op(OpKind::Copy, &[&gone, &a], Some(&out)), op(OpKind::Copy, &[&b], Some(&out))],
            vec!["znane wcześniej".into()],
        );
        match wait_end(&rx, id).last() {
            Some(JobEvent::Failed { issues, .. }) => {
                assert_eq!(issues.len(), 2, "{issues:?}");
                assert_eq!(issues[0], "znane wcześniej");
                assert!(issues[1].contains("gone"));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(names_in(&out), ["a", "b"], "the rest was copied");
        assert_eq!(q.take_steps(id).len(), 2);
    }

    /// Fails like a full disk.
    struct DiskFull;
    impl FileOpBackend for DiskFull {
        fn run(&self, _: &Op, _: &CancelToken, _: &mut dyn FnMut(u64, &Path)) -> Result<(), String> {
            Err(io_msg("Błąd zapisu", Path::new("x"), std::io::ErrorKind::StorageFull.into()))
        }
    }
    struct Panics;
    impl FileOpBackend for Panics {
        fn run(&self, _: &Op, _: &CancelToken, _: &mut dyn FnMut(u64, &Path)) -> Result<(), String> {
            panic!("bug")
        }
    }

    #[test]
    fn a_full_disk_or_a_crash_fails_the_job_and_the_queue_goes_on() {
        for be in [Arc::new(DiskFull) as Arc<dyn FileOpBackend>, Arc::new(Panics)] {
            let q = JobQueue::new(be);
            let rx = q.subscribe();
            for _ in 0..2 {
                let id = q.submit(op(OpKind::Copy, &[Path::new("/x")], Some(Path::new("/y"))));
                assert!(matches!(wait_end(&rx, id).last(), Some(JobEvent::Failed { issues, .. }) if issues.len() == 1));
            }
        }
    }

    #[test]
    fn checking_a_copy_notices_a_changed_byte() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        for r in [&a, &b] {
            fs::create_dir(r).unwrap();
            fs::write(r.join("f"), vec![1u8; 2_500_000]).unwrap();
        }
        let c = CancelToken::new();
        assert_eq!(same_content(&a, &b, &c), Ok(()));
        let mut bytes = vec![1u8; 2_500_000];
        bytes[2_400_000] = 2;
        fs::write(b.join("f"), bytes).unwrap();
        assert!(same_content(&a, &b, &c).is_err());
        fs::remove_file(b.join("f")).unwrap();
        assert!(same_content(&a, &b, &c).is_err());
    }

    #[test]
    fn renaming_never_replaces() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        fs::write(&a, "a").unwrap();
        fs::write(&b, "b").unwrap();
        assert!(rename_new(&a, &b).is_err());
        assert_eq!(fs::read_to_string(&b).unwrap(), "b");
    }
}
