//! Search below a folder: the quick filter also finds matching names in subfolders.

use crate::entry::{Entry, EntryKind};
use crate::filter::NameMatcher;
use crate::CancelToken;
use std::path::Path;

/// Walk every subfolder of `root` (not `root`'s own items: the list already has those)
/// and hand matching entries to `found` in batches. Links are not followed; hidden and
/// system folders are skipped unless `show_hidden`. Stops after `max` matches.
/// Returns how many folders were read.
pub fn find_below(
    root: &Path,
    query: &str,
    show_hidden: bool,
    max: usize,
    cancel: &CancelToken,
    found: &mut dyn FnMut(Vec<Entry>, usize),
) -> usize {
    let m = NameMatcher::new(query);
    let walk_into = |e: &Entry| e.kind == EntryKind::Dir && !e.denied && (show_hidden || !(e.hidden || e.system));
    let mut queue: std::collections::VecDeque<std::path::PathBuf> = std::collections::VecDeque::new();
    let mut read = 0usize;
    let mut left = max;
    // Root's own items are already listed: only queue its folders.
    crate::listing::list_dir(root, 1024, cancel, &mut |ev| {
        if let crate::listing::ListEvent::Batch(b) = ev {
            queue.extend(b.iter().filter(|e| walk_into(e)).map(|e| e.path.to_path_buf()));
        }
    });
    read += 1;
    while let Some(dir) = queue.pop_front() {
        if cancel.is_cancelled() || left == 0 {
            break;
        }
        let mut hits = Vec::new();
        crate::listing::list_dir(&dir, 1024, cancel, &mut |ev| {
            if let crate::listing::ListEvent::Batch(b) = ev {
                for e in b {
                    if walk_into(&e) {
                        queue.push_back(e.path.to_path_buf());
                    }
                    if left > hits.len() && (show_hidden || !(e.hidden || e.system)) && m.matches(&e.name) {
                        hits.push(e);
                    }
                }
            }
        });
        read += 1;
        if cancel.is_cancelled() {
            break;
        }
        left -= hits.len();
        if !hits.is_empty() || read % 64 == 0 {
            found(hits, read);
        }
    }
    read
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn names(root: &Path, q: &str, hidden: bool, max: usize) -> Vec<String> {
        let mut out = Vec::new();
        find_below(root, q, hidden, max, &CancelToken::new(), &mut |b, _| out.extend(b));
        let mut v: Vec<String> =
            out.iter().map(|e| e.path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/")).collect();
        v.sort();
        v
    }

    fn tree() -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        fs::create_dir_all(r.join("a/b/c")).unwrap();
        fs::create_dir_all(r.join("raport_dir")).unwrap();
        fs::write(r.join("raport.txt"), b"").unwrap(); // root item: not reported
        fs::write(r.join("a/Raport 1.pdf"), b"").unwrap();
        fs::write(r.join("a/b/inne.txt"), b"").unwrap();
        fs::write(r.join("a/b/c/raport-final.docx"), b"").unwrap();
        fs::write(r.join("raport_dir/x.txt"), b"").unwrap();
        t
    }

    #[test]
    fn finds_matches_in_every_subfolder_but_not_root_items() {
        let t = tree();
        assert_eq!(names(t.path(), "raport", false, 100), vec!["a/Raport 1.pdf", "a/b/c/raport-final.docx"]);
    }

    #[test]
    fn wildcards_work_like_the_filter() {
        let t = tree();
        assert_eq!(names(t.path(), "*.txt", false, 100), vec!["a/b/inne.txt", "raport_dir/x.txt"]);
    }

    #[test]
    fn stops_at_max() {
        let t = tree();
        assert_eq!(names(t.path(), "t", false, 2).len(), 2);
    }

    #[test]
    fn cancel_stops_the_walk() {
        let t = tree();
        let c = CancelToken::new();
        c.cancel();
        let mut n = 0;
        find_below(t.path(), "raport", false, 100, &c, &mut |b, _| n += b.len());
        assert_eq!(n, 0);
    }

    #[cfg(unix)]
    #[test]
    fn hidden_folders_only_when_shown_and_links_not_followed() {
        let t = tree();
        let r = t.path();
        fs::create_dir_all(r.join(".ukryty")).unwrap();
        fs::write(r.join(".ukryty/raport.md"), b"").unwrap();
        std::os::unix::fs::symlink(r.join("a"), r.join("a/b/petla")).unwrap();
        assert_eq!(names(r, "raport", false, 100), vec!["a/Raport 1.pdf", "a/b/c/raport-final.docx"]);
        assert_eq!(names(r, "raport", true, 100), vec![".ukryty/raport.md", "a/Raport 1.pdf", "a/b/c/raport-final.docx"]);
    }

    #[test]
    fn matcher_matches_single_names() {
        let m = NameMatcher::new("RAP");
        assert!(m.matches("raport.txt"));
        assert!(!m.matches("inne"));
        let w = NameMatcher::new("*.TXT");
        assert!(w.matches("a.txt") && !w.matches("a.txt.bak"));
    }
}
