//! Streaming directory listing.
//!
//! `list_dir` is blocking and meant to run on a background thread. Entries are
//! delivered in batches so the UI can show the first rows long before a huge
//! folder has been read completely.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use crate::{CancelToken, Entry, EntryKind};

/// Events produced by [`list_dir`]. After `Error` or `Done` nothing else is sent;
/// after cancellation nothing at all is sent.
#[derive(Debug, Clone)]
pub enum ListEvent {
    Batch(Vec<Entry>),
    /// Result lists: a short note per item (shown in the location column).
    Notes(Vec<(PathBuf, String)>),
    /// Result lists still working: what they are doing ("Szukam… 1 200 plików").
    Status(String),
    Done { total: usize },
    Error(String),
}

/// Paths at least this long (UTF-16 units) get the `\\?\` prefix on Windows.
pub const LONG_PATH_THRESHOLD: usize = 248;

/// Returns a path usable with Win32 calls regardless of length: on Windows, when
/// the path is ≥ 248 chars, it is made absolute and prefixed with `\\?\`
/// (or `\\?\UNC\` for `\\server\share`). Identity on other platforms.
pub fn long_path(p: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        if p.as_os_str().len() < LONG_PATH_THRESHOLD {
            return p.to_path_buf();
        }
        let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
        match abs.to_str() {
            Some(s) => PathBuf::from(win_long_path_str(s)),
            None => abs,
        }
    }
    #[cfg(not(windows))]
    {
        p.to_path_buf()
    }
}

/// Platform-independent string logic behind [`long_path`] (Windows semantics).
/// Relative paths and already-prefixed paths are returned unchanged.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) fn win_long_path_str(s: &str) -> String {
    if s.encode_utf16().count() < LONG_PATH_THRESHOLD {
        return s.to_string();
    }
    let s = s.replace('/', "\\");
    if s.starts_with(r"\\?\") || s.starts_with(r"\\.\") {
        return s;
    }
    if let Some(rest) = s.strip_prefix(r"\\") {
        return format!(r"\\?\UNC\{rest}");
    }
    let b = s.as_bytes();
    let drive_abs = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\';
    if drive_abs {
        format!(r"\\?\{s}")
    } else {
        s
    }
}

/// One raw directory entry, shared by the listing and the size scanner.
#[derive(Debug)]
pub(crate) struct RawEntry {
    pub name: OsString,
    pub kind: EntryKind,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub hidden: bool,
    pub system: bool,
    pub readonly: bool,
    pub denied: bool,
}

impl RawEntry {
    fn into_entry(self, dir: &Path) -> Entry {
        let path: Arc<Path> = Arc::from(dir.join(&self.name));
        let name = self.name.to_string_lossy();
        let ext = match (self.kind, name.rfind('.')) {
            (EntryKind::File, Some(i)) if i > 0 => name[i + 1..].to_lowercase(),
            _ => String::new(),
        };
        Entry {
            name: Arc::from(&*name),
            path,
            kind: self.kind,
            size: self.size,
            modified: self.modified,
            hidden: self.hidden,
            system: self.system,
            readonly: self.readonly,
            denied: self.denied,
            ext: Arc::from(ext),
        }
    }
}

/// Enumerates `dir` (without `.`/`..`), calling `f` for every entry until it
/// returns `false`. Fails only if the directory itself cannot be opened;
/// unreadable individual entries are reported with `denied = true`.
/// Never follows symlinks / name-surrogate reparse points (they are `Link`).
pub(crate) fn read_dir_raw(dir: &Path, f: &mut dyn FnMut(RawEntry) -> bool) -> io::Result<()> {
    #[cfg(windows)]
    {
        win::read_dir_raw(dir, f)
    }
    #[cfg(not(windows))]
    {
        std_read_dir_raw(dir, f)
    }
}

#[cfg(not(windows))]
fn std_read_dir_raw(dir: &Path, f: &mut dyn FnMut(RawEntry) -> bool) -> io::Result<()> {
    let rd = std::fs::read_dir(long_path(dir))?;
    for item in rd {
        let Ok(de) = item else { continue };
        let name = de.file_name();
        #[cfg(unix)]
        let hidden = {
            use std::os::unix::ffi::OsStrExt;
            name.as_bytes().first() == Some(&b'.')
        };
        #[cfg(not(unix))]
        let hidden = false;
        // DirEntry::metadata does not traverse symlinks.
        let raw = match de.metadata() {
            Ok(md) => {
                let ft = md.file_type();
                let kind = if ft.is_symlink() {
                    EntryKind::Link
                } else if ft.is_dir() {
                    EntryKind::Dir
                } else {
                    EntryKind::File
                };
                RawEntry {
                    name,
                    kind,
                    size: if kind == EntryKind::File { md.len() } else { 0 },
                    modified: md.modified().ok(),
                    hidden,
                    system: false,
                    readonly: md.permissions().readonly(),
                    denied: false,
                }
            }
            Err(_) => {
                let kind = match de.file_type() {
                    Ok(ft) if ft.is_symlink() => EntryKind::Link,
                    Ok(ft) if ft.is_dir() => EntryKind::Dir,
                    _ => EntryKind::File,
                };
                RawEntry {
                    name,
                    kind,
                    size: 0,
                    modified: None,
                    hidden,
                    system: false,
                    readonly: false,
                    denied: true,
                }
            }
        };
        if !f(raw) {
            break;
        }
    }
    Ok(())
}

#[cfg(windows)]
mod win {
    use super::{long_path, RawEntry};
    use crate::EntryKind;
    use std::ffi::OsString;
    use std::io;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::Path;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{
        ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES, FILETIME, HANDLE, WIN32_ERROR,
    };
    use windows::Win32::Storage::FileSystem::{
        FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW,
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM, FIND_FIRST_EX_LARGE_FETCH,
        WIN32_FIND_DATAW,
    };

    struct FindHandle(HANDLE);
    impl Drop for FindHandle {
        fn drop(&mut self) {
            // SAFETY: handle came from a successful FindFirstFileExW.
            unsafe {
                let _ = FindClose(self.0);
            }
        }
    }

    fn filetime(ft: &FILETIME) -> Option<SystemTime> {
        let t = ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64;
        // 100 ns ticks since 1601-01-01; Unix epoch is 11644473600 s later.
        const EPOCH_DIFF: u64 = 116_444_736_000_000_000;
        if t == 0 {
            return None;
        }
        if t >= EPOCH_DIFF {
            UNIX_EPOCH.checked_add(Duration::from_nanos((t - EPOCH_DIFF).saturating_mul(100)))
        } else {
            UNIX_EPOCH.checked_sub(Duration::from_nanos((EPOCH_DIFF - t).saturating_mul(100)))
        }
    }

    fn to_raw(d: &WIN32_FIND_DATAW) -> Option<RawEntry> {
        let len = d.cFileName.iter().position(|&c| c == 0).unwrap_or(d.cFileName.len());
        let wname = &d.cFileName[..len];
        if wname == [b'.' as u16] || wname == [b'.' as u16, b'.' as u16] {
            return None;
        }
        let a = d.dwFileAttributes;
        let is_dir = a & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
        // dwReserved0 holds the reparse tag; only name surrogates (symlinks,
        // junctions, mount points) redirect elsewhere. Cloud/dedup placeholders
        // behave like ordinary files/dirs.
        let name_surrogate =
            a & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 && d.dwReserved0 & 0x2000_0000 != 0;
        let kind = if name_surrogate {
            EntryKind::Link
        } else if is_dir {
            EntryKind::Dir
        } else {
            EntryKind::File
        };
        Some(RawEntry {
            name: OsString::from_wide(wname),
            kind,
            size: if kind == EntryKind::File {
                ((d.nFileSizeHigh as u64) << 32) | d.nFileSizeLow as u64
            } else {
                0
            },
            modified: filetime(&d.ftLastWriteTime),
            hidden: a & FILE_ATTRIBUTE_HIDDEN.0 != 0,
            system: a & FILE_ATTRIBUTE_SYSTEM.0 != 0,
            readonly: a & FILE_ATTRIBUTE_READONLY.0 != 0,
            denied: false,
        })
    }

    pub(super) fn read_dir_raw(
        dir: &Path,
        f: &mut dyn FnMut(RawEntry) -> bool,
    ) -> io::Result<()> {
        let pattern = long_path(&dir.join("*"));
        let wide: Vec<u16> = pattern.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut data = WIN32_FIND_DATAW::default();
        // SAFETY: `wide` is NUL-terminated and outlives the call; `data` is a
        // valid WIN32_FIND_DATAW, which is what FindExInfoBasic fills.
        let first = unsafe {
            FindFirstFileExW(
                PCWSTR(wide.as_ptr()),
                FindExInfoBasic,
                &mut data as *mut WIN32_FIND_DATAW as *mut core::ffi::c_void,
                FindExSearchNameMatch,
                None,
                FIND_FIRST_EX_LARGE_FETCH,
            )
        };
        let handle = match first {
            Ok(h) => FindHandle(h),
            Err(e) => {
                // An empty drive root has no "." entry and reports FILE_NOT_FOUND.
                if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() && dir.is_dir() {
                    return Ok(());
                }
                return Err(match WIN32_ERROR::from_error(&e) {
                    Some(w) => io::Error::from_raw_os_error(w.0 as i32),
                    None => io::Error::other(e.message()),
                });
            }
        };
        loop {
            if let Some(raw) = to_raw(&data) {
                if !f(raw) {
                    return Ok(());
                }
            }
            // SAFETY: valid handle and buffer.
            if let Err(e) = unsafe { FindNextFileW(handle.0, &mut data) } {
                if e.code() == ERROR_NO_MORE_FILES.to_hresult() {
                    return Ok(());
                }
                return Err(io::Error::other(e.message()));
            }
        }
    }
}

/// Lists `dir`, sending entries in batches through `out`. Blocking; run it on a
/// background thread. The first batch is flushed after `batch.min(256)` entries
/// so the first rows appear quickly, later ones after `batch` entries.
/// A missing/unreadable directory produces exactly one `Error`.
pub fn list_dir(dir: &Path, batch: usize, cancel: &CancelToken, out: &mut dyn FnMut(ListEvent)) {
    let batch = batch.max(1);
    let mut limit = batch.min(256);
    let mut buf: Vec<Entry> = Vec::with_capacity(limit);
    let mut total = 0usize;
    let mut cancelled = cancel.is_cancelled();
    if cancelled {
        return;
    }
    let res = read_dir_raw(dir, &mut |raw| {
        buf.push(raw.into_entry(dir));
        total += 1;
        if buf.len() >= limit {
            out(ListEvent::Batch(std::mem::replace(&mut buf, Vec::with_capacity(batch))));
            limit = batch;
            if cancel.is_cancelled() {
                cancelled = true;
                return false;
            }
        }
        true
    });
    if cancelled || cancel.is_cancelled() {
        return;
    }
    match res {
        Ok(()) => {
            if !buf.is_empty() {
                out(ListEvent::Batch(buf));
            }
            out(ListEvent::Done { total });
        }
        Err(e) => out(ListEvent::Error(format!("{}: {e}", dir.display()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CancelToken, EntryKind};
    use std::fs;

    fn collect(dir: &Path, batch: usize, cancel: &CancelToken) -> Vec<ListEvent> {
        let mut ev = Vec::new();
        list_dir(dir, batch, cancel, &mut |e| ev.push(e));
        ev
    }

    #[test]
    fn lists_all_in_batches() {
        let t = tempfile::tempdir().unwrap();
        for i in 0..1000 {
            fs::write(t.path().join(format!("f{i}.txt")), b"x").unwrap();
        }
        let ev = collect(t.path(), 100, &CancelToken::new());
        match ev.first() {
            Some(ListEvent::Batch(b)) => assert!(!b.is_empty() && b.len() <= 256),
            _ => panic!("first event must be a Batch"),
        }
        let sum: usize = ev
            .iter()
            .map(|e| match e {
                ListEvent::Batch(b) => b.len(),
                _ => 0,
            })
            .sum();
        assert_eq!(sum, 1000);
        assert!(matches!(ev.last(), Some(ListEvent::Done { total: 1000 })));
        assert!(!ev.iter().any(|e| matches!(e, ListEvent::Error(_))));
    }

    #[test]
    fn cancel_stops_early() {
        let t = tempfile::tempdir().unwrap();
        for i in 0..1000 {
            fs::write(t.path().join(format!("f{i}")), b"").unwrap();
        }
        let cancel = CancelToken::new();
        let mut batches = 0;
        list_dir(t.path(), 10, &cancel, &mut |e| {
            if let ListEvent::Batch(_) = e {
                batches += 1;
                cancel.cancel();
            }
        });
        assert_eq!(batches, 1);
    }

    #[test]
    fn missing_dir_reports_error() {
        let t = tempfile::tempdir().unwrap();
        let ev = collect(&t.path().join("nope"), 100, &CancelToken::new());
        assert_eq!(ev.len(), 1);
        assert!(matches!(ev[0], ListEvent::Error(_)));
    }

    #[test]
    fn long_path_works() {
        let t = tempfile::tempdir().unwrap();
        let mut p = t.path().to_path_buf();
        while p.as_os_str().len() <= 300 {
            p.push("a_rather_long_directory_name_0123456789");
        }
        fs::create_dir_all(long_path(&p)).unwrap();
        fs::write(long_path(&p.join("bottom.txt")), b"hello").unwrap();
        let ev = collect(&p, 100, &CancelToken::new());
        let names: Vec<_> = ev
            .iter()
            .flat_map(|e| match e {
                ListEvent::Batch(b) => b.clone(),
                _ => vec![],
            })
            .collect();
        assert_eq!(names.len(), 1);
        assert_eq!(&*names[0].name, "bottom.txt");
        assert_eq!(names[0].size, 5);
        assert_eq!(&*names[0].ext, "txt");
        assert_eq!(names[0].kind, EntryKind::File);
    }

    #[cfg(unix)]
    #[test]
    fn link_kind() {
        let t = tempfile::tempdir().unwrap();
        fs::create_dir(t.path().join("real")).unwrap();
        std::os::unix::fs::symlink(t.path().join("real"), t.path().join("lnk")).unwrap();
        let ev = collect(t.path(), 100, &CancelToken::new());
        let mut all: Vec<_> = ev
            .into_iter()
            .flat_map(|e| match e {
                ListEvent::Batch(b) => b,
                _ => vec![],
            })
            .collect();
        all.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(all.len(), 2);
        assert_eq!(&*all[0].name, "lnk");
        assert_eq!(all[0].kind, EntryKind::Link);
        assert_eq!(all[1].kind, EntryKind::Dir);
    }

    #[test]
    fn long_path_prefix_logic() {
        let short = r"C:\Users\x";
        assert_eq!(win_long_path_str(short), short);
        let long = format!(r"C:\{}", "a".repeat(250));
        assert_eq!(win_long_path_str(&long), format!(r"\\?\{long}"));
        let unc = format!(r"\\server\share\{}", "b".repeat(250));
        assert_eq!(
            win_long_path_str(&unc),
            format!(r"\\?\UNC\server\share\{}", "b".repeat(250))
        );
        let already = format!(r"\\?\C:\{}", "c".repeat(250));
        assert_eq!(win_long_path_str(&already), already);
        // forward slashes are not normalised by the \\?\ namespace
        let fwd = format!("C:/{}/x", "d".repeat(250));
        assert_eq!(win_long_path_str(&fwd), format!(r"\\?\C:\{}\x", "d".repeat(250)));
    }
}
