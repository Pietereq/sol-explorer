//! Directory change notifications.
use ek_core::CancelToken;
use std::path::Path;
use std::time::{Duration, Instant};

/// Quiet time after the last change before `on_change` fires.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const DEBOUNCE: Duration = Duration::from_millis(150);
/// Under a constant stream of changes, fire at least this often.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const MAX_WAIT: Duration = Duration::from_millis(1000);

/// Trailing-edge debounce with a maximum wait.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct Debouncer {
    quiet: Duration,
    max_wait: Duration,
    first: Option<Instant>,
    last: Option<Instant>,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Debouncer {
    pub(crate) fn new(quiet: Duration, max_wait: Duration) -> Self {
        Self { quiet, max_wait, first: None, last: None }
    }
    /// A change happened at `now`.
    pub(crate) fn event(&mut self, now: Instant) {
        self.first.get_or_insert(now);
        self.last = Some(now);
    }
    /// True once when a burst of changes has settled (or waited too long).
    pub(crate) fn poll(&mut self, now: Instant) -> bool {
        let (Some(first), Some(last)) = (self.first, self.last) else { return false };
        if now.saturating_duration_since(last) >= self.quiet || now.saturating_duration_since(first) >= self.max_wait {
            self.first = None;
            self.last = None;
            true
        } else {
            false
        }
    }
}

/// Calls `on_change` (from a background thread) whenever the contents of
/// `dir` change — entries added, removed, renamed, resized or rewritten —
/// debounced by 150 ms. Returns immediately; the watcher thread ends when
/// `cancel` is set (within ~100 ms) or `dir` disappears (after one last
/// `on_change`). Windows: `ReadDirectoryChangesW`; elsewhere: 1 s polling.
pub fn watch(dir: &Path, cancel: CancelToken, on_change: impl Fn() + Send + 'static) {
    let dir = dir.to_path_buf();
    let spawned = std::thread::Builder::new().name("ek-watch".into()).spawn(move || {
        #[cfg(windows)]
        win::run(&dir, &cancel, &on_change);
        #[cfg(not(windows))]
        poll::run(&dir, &cancel, &on_change);
    });
    // Thread creation only fails when the system is out of resources; the
    // folder then simply is not refreshed automatically.
    let _ = spawned;
}

/// Polling fallback (non-Windows): fingerprint of names, sizes and mtimes.
#[cfg(any(not(windows), test))]
pub(crate) mod poll {
    use super::*;
    use std::hash::{Hash, Hasher};

    pub(crate) fn fingerprint(dir: &Path) -> Option<u64> {
        let rd = std::fs::read_dir(dir).ok()?;
        let mut items: Vec<(std::ffi::OsString, u64, Option<std::time::SystemTime>)> = rd
            .flatten()
            .map(|e| {
                let m = e.metadata().ok();
                (e.file_name(), m.as_ref().map_or(0, |m| m.len()), m.and_then(|m| m.modified().ok()))
            })
            .collect();
        items.sort();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        items.hash(&mut h);
        Some(h.finish())
    }

    #[cfg_attr(windows, allow(dead_code))]
    pub(crate) fn run(dir: &Path, cancel: &CancelToken, on_change: &dyn Fn()) {
        let mut last = fingerprint(dir);
        loop {
            for _ in 0..10 {
                if cancel.is_cancelled() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            let now = fingerprint(dir);
            if now != last {
                on_change();
                if now.is_none() {
                    return; // folder gone
                }
                last = now;
            }
        }
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use crate::util::wide_kernel;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_ATTRIBUTES,
        FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject};

    struct Handle(HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    pub(super) fn run(dir: &Path, cancel: &CancelToken, on_change: &dyn Fn()) {
        let w = wide_kernel(dir);
        let Ok(h) = (unsafe {
            CreateFileW(
                PCWSTR(w.as_ptr()),
                FILE_LIST_DIRECTORY.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                None,
            )
        }) else {
            return;
        };
        let dir_h = Handle(h);
        let Ok(ev) = (unsafe { CreateEventW(None, true, false, PCWSTR::null()) }) else { return };
        let event = Handle(ev);
        let filter = FILE_NOTIFY_CHANGE_FILE_NAME
            | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_SIZE
            | FILE_NOTIFY_CHANGE_LAST_WRITE
            | FILE_NOTIFY_CHANGE_ATTRIBUTES;
        // DWORD-aligned buffer, as ReadDirectoryChangesW requires. We only
        // need "something changed", not the details.
        let mut buf = vec![0u32; 16 * 1024];
        let mut deb = Debouncer::new(DEBOUNCE, MAX_WAIT);
        loop {
            let mut ov = OVERLAPPED { hEvent: event.0, ..Default::default() };
            unsafe {
                let _ = ResetEvent(event.0);
            }
            let issued = unsafe {
                ReadDirectoryChangesW(
                    dir_h.0,
                    buf.as_mut_ptr() as *mut _,
                    (buf.len() * 4) as u32,
                    false,
                    filter,
                    None,
                    Some(&mut ov as *mut OVERLAPPED),
                    None,
                )
            };
            if issued.is_err() {
                on_change(); // folder deleted or unreachable
                return;
            }
            loop {
                let signalled = unsafe { WaitForSingleObject(event.0, 50) } == WAIT_OBJECT_0;
                if signalled {
                    let mut n = 0u32;
                    if unsafe { GetOverlappedResult(dir_h.0, &ov, &mut n, false) }.is_err() {
                        on_change(); // handle no longer valid: folder gone
                        return;
                    }
                    // n == 0 means the buffer overflowed: still "changed".
                    deb.event(Instant::now());
                }
                if deb.poll(Instant::now()) {
                    on_change();
                }
                if cancel.is_cancelled() {
                    if !signalled {
                        unsafe {
                            let _ = CancelIoEx(dir_h.0, Some(&ov as *const OVERLAPPED));
                            let mut n = 0u32;
                            // Wait until the kernel is done with `ov`/`buf`.
                            let _ = GetOverlappedResult(dir_h.0, &ov, &mut n, true);
                        }
                    }
                    return;
                }
                if signalled {
                    break; // re-arm
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn debounce_fires_once_after_quiet_time() {
        let t0 = Instant::now();
        let mut d = Debouncer::new(ms(150), ms(1000));
        assert!(!d.poll(t0), "nothing pending");
        d.event(t0);
        d.event(t0 + ms(100));
        assert!(!d.poll(t0 + ms(200)), "only 100 ms since the last event");
        assert!(d.poll(t0 + ms(250)));
        assert!(!d.poll(t0 + ms(400)), "fires once per burst");
    }

    #[test]
    fn debounce_max_wait_under_constant_changes() {
        let t0 = Instant::now();
        let mut d = Debouncer::new(ms(150), ms(1000));
        let mut fired = 0;
        for i in 0..30u64 {
            let t = t0 + ms(i * 100);
            d.event(t);
            if d.poll(t) {
                fired += 1;
            }
        }
        assert!((2..=3).contains(&fired), "fired {fired} times in 3 s of non-stop changes");
    }

    #[test]
    fn fingerprint_changes_with_contents() {
        let d = tempfile::tempdir().unwrap();
        let a = poll::fingerprint(d.path()).unwrap();
        assert_eq!(poll::fingerprint(d.path()).unwrap(), a);
        std::fs::write(d.path().join("x.txt"), b"1").unwrap();
        let b = poll::fingerprint(d.path()).unwrap();
        assert_ne!(a, b);
        std::fs::write(d.path().join("x.txt"), b"12").unwrap();
        assert_ne!(poll::fingerprint(d.path()).unwrap(), b, "size change");
        assert!(poll::fingerprint(&d.path().join("missing")).is_none());
    }

    #[test]
    fn watch_reports_new_file_and_stops_on_cancel() {
        let d = tempfile::tempdir().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let h = hits.clone();
        let cancel = CancelToken::new();
        watch(d.path(), cancel.clone(), move || {
            h.fetch_add(1, Ordering::SeqCst);
        });
        std::thread::sleep(ms(300));
        std::fs::write(d.path().join("nowy.txt"), b"x").unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while hits.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            std::thread::sleep(ms(50));
        }
        assert!(hits.load(Ordering::SeqCst) >= 1, "change not reported");
        cancel.cancel();
        std::thread::sleep(ms(300));
        let after = hits.load(Ordering::SeqCst);
        std::fs::write(d.path().join("drugi.txt"), b"x").unwrap();
        std::thread::sleep(ms(1500));
        assert_eq!(hits.load(Ordering::SeqCst), after, "no callbacks after cancel");
    }
}
