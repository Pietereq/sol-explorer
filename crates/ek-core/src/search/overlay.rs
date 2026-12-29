//! Changes on disk since the name index was built, laid over it when searching.

use super::index::{Hit, hit_of, skip_dir};
use crate::EntryKind;
use crate::listing::read_dir_raw;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// One change, looked up on disk once and then applied to every overlay that needs it.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Gone(PathBuf),
    /// `fresh`: it was not there a moment ago.
    Put { hit: Hit, fresh: bool },
}

#[derive(Clone, Debug, Default)]
pub struct Overlay {
    /// Lower-cased paths that went away, with everything below them.
    gone: HashSet<String>,
    /// By lower-cased path: new and changed items, with `fresh` as above.
    added: BTreeMap<String, (Hit, bool)>,
}

fn key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

fn skipped(p: &Path) -> bool {
    p.components().any(|c| skip_dir(&c.as_os_str().to_string_lossy()))
}

/// `path` appeared or was renamed to this. A folder comes with all it holds (Windows
/// reports only the folder itself), at most `max` items.
pub fn appeared(path: &Path, max: usize) -> Vec<Change> {
    let Some(hit) = hit_of(path).filter(|_| !skipped(path)) else { return Vec::new() };
    let mut stack = if hit.is_dir { vec![path.to_path_buf()] } else { Vec::new() };
    let mut out = vec![Change::Put { hit, fresh: true }];
    while let Some(dir) = stack.pop() {
        let _ = read_dir_raw(&dir, &mut |e| {
            let is_dir = e.kind == EntryKind::Dir;
            let p = dir.join(&e.name);
            if is_dir && !e.denied && !skip_dir(&e.name.to_string_lossy()) {
                stack.push(p.clone());
            }
            out.push(Change::Put { hit: Hit { path: p, is_dir, size: e.size, modified: e.modified }, fresh: true });
            out.len() < max
        });
        if out.len() >= max {
            break;
        }
    }
    out
}

/// `path` was written to. Folders are left out: only their date changed.
pub fn modified(path: &Path) -> Option<Change> {
    hit_of(path).filter(|h| !h.is_dir && !skipped(path)).map(|hit| Change::Put { hit, fresh: false })
}

impl Overlay {
    pub fn len(&self) -> usize {
        self.gone.len() + self.added.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn apply(&mut self, c: &Change) {
        match c {
            Change::Gone(p) => {
                let k = key(p);
                let below = format!("{}{}", k.trim_end_matches(std::path::MAIN_SEPARATOR), std::path::MAIN_SEPARATOR);
                let inside: Vec<String> = self.added.range(below.clone()..).take_while(|(a, _)| a.starts_with(&below)).map(|(a, _)| a.clone()).collect();
                for a in inside {
                    self.added.remove(&a);
                }
                // Something that came and went since the index was built is not in it.
                let only_here = self.added.remove(&k).is_some_and(|(_, fresh)| fresh);
                if !only_here {
                    self.gone.insert(k);
                }
            }
            Change::Put { hit, fresh } => {
                let k = key(&hit.path);
                // A path that went away before may still be in the index.
                let was_fresh = self.added.get(&k).is_some_and(|(_, f)| *f);
                let fresh = (*fresh || was_fresh) && !self.gone.contains(&k);
                self.added.insert(k, (hit.clone(), fresh));
            }
        }
    }

    pub(super) fn added(&self) -> impl Iterator<Item = &Hit> {
        self.added.values().map(|(h, _)| h)
    }

    /// Is the index's own entry for `p` out of date?
    pub(super) fn hides(&self, p: &Path) -> bool {
        if self.is_empty() {
            return false;
        }
        let k = key(p);
        self.added.contains_key(&k)
            || (!self.gone.is_empty()
                && (self.gone.contains(&k) || k.match_indices(std::path::MAIN_SEPARATOR).any(|(i, _)| self.gone.contains(&k[..i]))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CancelToken;
    use crate::search::{NameIndex, Query};
    use std::sync::atomic::AtomicUsize;
    use std::time::SystemTime;

    fn found(idx: &NameIndex, o: &Overlay, q: &str, scope: Option<&Path>) -> Vec<String> {
        let mut v: Vec<String> = idx
            .search_with(&Query::parse(q), scope, 100, SystemTime::now(), o)
            .iter()
            .map(|h| h.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn follows_what_happens_on_disk() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        std::fs::create_dir_all(r.join("stary/głęboko")).unwrap();
        std::fs::write(r.join("stary/raport1.txt"), "x").unwrap();
        std::fs::write(r.join("stary/głęboko/raport2.txt"), "x").unwrap();
        let idx = NameIndex::build(&[r.to_path_buf()], 1, &CancelToken::new(), &AtomicUsize::new(0));
        let mut o = Overlay::default();
        assert_eq!(found(&idx, &o, "raport", None), ["raport1.txt", "raport2.txt"]);

        // A new file, then a change of its size.
        let new = r.join("raport3.txt");
        std::fs::write(&new, "x").unwrap();
        appeared(&new, 100).iter().for_each(|c| o.apply(c));
        std::fs::write(&new, vec![0u8; 5000]).unwrap();
        o.apply(&modified(&new).unwrap());
        assert_eq!(found(&idx, &o, "raport size:>4kb", None), ["raport3.txt"]);

        // Renaming a folder moves everything in it.
        std::fs::rename(r.join("stary"), r.join("nowy")).unwrap();
        o.apply(&Change::Gone(r.join("stary")));
        appeared(&r.join("nowy"), 100).iter().for_each(|c| o.apply(c));
        assert_eq!(found(&idx, &o, "raport", None), ["raport1.txt", "raport2.txt", "raport3.txt"]);
        assert_eq!(found(&idx, &o, "raport", Some(&r.join("stary"))), Vec::<String>::new());
        assert_eq!(found(&idx, &o, "raport", Some(&r.join("nowy"))), ["raport1.txt", "raport2.txt"]);

        // Deleting; a file the index never knew leaves no trace.
        let before = o.gone.len();
        o.apply(&Change::Gone(new));
        assert_eq!(o.gone.len(), before);
        o.apply(&Change::Gone(r.join("nowy")));
        assert_eq!(found(&idx, &o, "raport", None), Vec::<String>::new());
    }

    #[test]
    fn a_changed_file_is_listed_once() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("plik.txt");
        std::fs::write(&f, "x").unwrap();
        let idx = NameIndex::build(&[d.path().to_path_buf()], 1, &CancelToken::new(), &AtomicUsize::new(0));
        let mut o = Overlay::default();
        o.apply(&modified(&f).unwrap());
        assert_eq!(found(&idx, &o, "plik", None), ["plik.txt"]);
        // Saved the careful way: old one deleted, new one renamed into place, then deleted.
        o.apply(&Change::Gone(f.clone()));
        appeared(&f, 10).iter().for_each(|c| o.apply(c));
        assert_eq!(found(&idx, &o, "plik", None), ["plik.txt"]);
        o.apply(&Change::Gone(f));
        assert_eq!(found(&idx, &o, "plik", None), Vec::<String>::new());
    }
}
