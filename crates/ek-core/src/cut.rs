//! Items that were cut (Ctrl+X) and wait to be pasted: shown faded, like in Windows
//! Explorer. The marks go away when the clipboard changes (anything copied anywhere,
//! seen through the clipboard's sequence number) or when they are pasted.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Default)]
pub struct CutMarks {
    keys: HashSet<String>,
    /// Clipboard sequence number right after our cut.
    seq: Option<u32>,
}

fn key(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

impl CutMarks {
    pub fn set(&mut self, paths: &[PathBuf], seq: Option<u32>) {
        self.keys = paths.iter().map(|p| key(p)).collect();
        self.seq = seq;
    }

    pub fn clear(&mut self) {
        self.keys.clear();
        self.seq = None;
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn contains(&self, p: &Path) -> bool {
        !self.keys.is_empty() && self.keys.contains(&key(p))
    }

    /// Drop the marks when the clipboard holds something else now. Returns whether
    /// anything changed (the view then repaints).
    pub fn sync(&mut self, current_seq: Option<u32>) -> bool {
        match (self.seq, current_seq) {
            (Some(ours), Some(now)) if ours != now && !self.keys.is_empty() => {
                self.clear();
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_are_case_insensitive_and_cleared() {
        let mut c = CutMarks::default();
        c.set(&[PathBuf::from(r"C:\Dane\Raport.pdf"), PathBuf::from(r"C:\Dane\Foto")], Some(7));
        assert!(c.contains(Path::new(r"c:\dane\RAPORT.pdf")));
        assert!(c.contains(Path::new(r"C:\Dane\Foto\")));
        assert!(!c.contains(Path::new(r"C:\Dane\Inny.txt")));
        c.set(&[PathBuf::from(r"C:\x")], Some(9));
        assert!(!c.contains(Path::new(r"C:\Dane\Raport.pdf")), "a new cut replaces the old one");
        c.clear();
        assert!(c.is_empty());
    }

    #[test]
    fn a_clipboard_change_ends_the_cut() {
        let mut c = CutMarks::default();
        c.set(&[PathBuf::from(r"C:\a")], Some(10));
        assert!(!c.sync(Some(10)), "still our cut");
        assert!(c.contains(Path::new(r"C:\a")));
        assert!(c.sync(Some(11)), "something else was copied");
        assert!(c.is_empty());
        assert!(!c.sync(Some(12)), "nothing left to drop");
    }

    #[test]
    fn without_a_sequence_number_marks_stay() {
        let mut c = CutMarks::default();
        c.set(&[PathBuf::from("/a")], None);
        assert!(!c.sync(None));
        assert!(c.contains(Path::new("/a")));
    }
}
