//! A small log file next to the settings (`dziennik.txt`): crashes and failed
//! operations. It stays on this computer; the settings page has a button to open it.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

pub const FILE: &str = "dziennik.txt";
/// At this size the file becomes `dziennik.old.txt` and a new one starts.
const MAX: u64 = 512 * 1024;

static DIR: OnceLock<PathBuf> = OnceLock::new();
static LOCK: Mutex<()> = Mutex::new(());

/// Log into `dir` from now on, and note crashes there.
pub fn init(dir: &Path) {
    if DIR.set(dir.to_path_buf()).is_err() {
        return;
    }
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        write(&format!("CRASH {info}\n{}", std::backtrace::Backtrace::force_capture()));
        before(info);
    }));
}

/// The log file, once [`init`] was called.
pub fn path() -> Option<PathBuf> {
    DIR.get().map(|d| d.join(FILE))
}

pub fn write(text: &str) {
    if let Some(d) = DIR.get() {
        let _ = append(d, text);
    }
}

fn append(dir: &Path, text: &str) -> std::io::Result<()> {
    let _one = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::create_dir_all(dir)?;
    let file = dir.join(FILE);
    if std::fs::metadata(&file).is_ok_and(|m| m.len() > MAX) {
        std::fs::rename(&file, file.with_extension("old.txt"))?;
    }
    let secs = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let version = env!("CARGO_PKG_VERSION");
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(file)?;
    writeln!(f, "[{} UTC, {version}] {text}", utc(secs))
}

/// "2026-12-29 14:05:09"
fn utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64 + 719_468;
    let (era, doe) = (days / 146_097, days % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    let t = secs % 86_400;
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_read_well() {
        assert_eq!(utc(0), "1970-01-01 00:00:00");
        assert_eq!(utc(1_700_000_000), "2023-11-14 22:13:20");
        assert_eq!(utc(1_709_210_096), "2024-02-29 12:34:56");
    }

    #[test]
    fn appends_and_starts_over_when_big() {
        let d = tempfile::tempdir().unwrap();
        append(d.path(), "pierwszy").unwrap();
        append(d.path(), "drugi").unwrap();
        let text = std::fs::read_to_string(d.path().join(FILE)).unwrap();
        assert!(text.contains("pierwszy") && text.contains("drugi") && text.lines().count() == 2);
        std::fs::write(d.path().join(FILE), vec![b'x'; MAX as usize + 1]).unwrap();
        append(d.path(), "trzeci").unwrap();
        assert!(std::fs::metadata(d.path().join(FILE)).unwrap().len() < 1000);
        assert!(d.path().join("dziennik.old.txt").exists());
    }
}
