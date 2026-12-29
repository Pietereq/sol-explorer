//! Compare two folders (recursively): what is only on one side, what differs.
//! Files count as the same when size and date match (2 s tolerance, like FAT drives).

use crate::listing::read_dir_raw;
use crate::{CancelToken, EntryKind};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffKind {
    OnlyLeft,
    OnlyRight,
    NewerLeft,
    NewerRight,
    /// Same date, different size.
    Different,
}

impl DiffKind {
    pub fn label(self) -> &'static str {
        match self {
            DiffKind::OnlyLeft => crate::tr("Tylko w lewym", "Only in the left"),
            DiffKind::OnlyRight => crate::tr("Tylko w prawym", "Only in the right"),
            DiffKind::NewerLeft => crate::tr("Nowszy w lewym", "Newer in the left"),
            DiffKind::NewerRight => crate::tr("Nowszy w prawym", "Newer in the right"),
            DiffKind::Different => crate::tr("Różna zawartość", "Different contents"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Diff {
    /// Path relative to both folders.
    pub rel: PathBuf,
    pub kind: DiffKind,
    pub is_dir: bool,
}

#[derive(Clone, Copy)]
struct Info {
    is_dir: bool,
    size: u64,
    modified: Option<SystemTime>,
}

/// Names in `dir`, keyed for matching (case-insensitive on Windows).
fn read(dir: &Path) -> BTreeMap<String, (String, Info)> {
    let mut out = BTreeMap::new();
    let _ = read_dir_raw(dir, &mut |e| {
        let name = e.name.to_string_lossy().into_owned();
        let key = if cfg!(windows) { name.to_lowercase() } else { name.clone() };
        out.insert(key, (name, Info { is_dir: e.kind == EntryKind::Dir, size: e.size, modified: e.modified }));
        true
    });
    out
}

/// Differences between `left` and `right`, sorted by path. Equal items are left out.
pub fn compare_dirs(left: &Path, right: &Path, cancel: &CancelToken) -> Vec<Diff> {
    let mut out = Vec::new();
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        if cancel.is_cancelled() {
            return Vec::new();
        }
        let (a, b) = (read(&left.join(&rel)), read(&right.join(&rel)));
        for (key, (name, ia)) in &a {
            let path = rel.join(name);
            match b.get(key) {
                None => out.push(Diff { rel: path, kind: DiffKind::OnlyLeft, is_dir: ia.is_dir }),
                Some((_, ib)) if ia.is_dir && ib.is_dir => stack.push(path),
                Some((_, ib)) if ia.is_dir != ib.is_dir => out.push(Diff { rel: path, kind: DiffKind::Different, is_dir: false }),
                Some((_, ib)) => {
                    let secs = |t: Option<SystemTime>| t.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64);
                    let (ta, tb) = (secs(ia.modified), secs(ib.modified));
                    let kind = match (ta, tb) {
                        (Some(x), Some(y)) if x - y > 2 => Some(DiffKind::NewerLeft),
                        (Some(x), Some(y)) if y - x > 2 => Some(DiffKind::NewerRight),
                        _ if ia.size != ib.size => Some(DiffKind::Different),
                        _ => None,
                    };
                    if let Some(kind) = kind {
                        out.push(Diff { rel: path, kind, is_dir: false });
                    }
                }
            }
        }
        for (key, (name, ib)) in &b {
            if !a.contains_key(key) {
                out.push(Diff { rel: rel.join(name), kind: DiffKind::OnlyRight, is_dir: ib.is_dir });
            }
        }
    }
    out.sort_by(|x, y| x.rel.cmp(&y.rel));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn touch(p: &Path, data: &str, secs: u64) {
        std::fs::write(p, data).unwrap();
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(secs);
        std::fs::File::options().write(true).open(p).unwrap().set_modified(t).unwrap();
    }

    #[test]
    fn reports_only_on_one_side_newer_and_different() {
        let d = tempfile::tempdir().unwrap();
        let (l, r) = (d.path().join("L"), d.path().join("R"));
        for x in [&l, &r] {
            std::fs::create_dir_all(x.join("wspólny")).unwrap();
        }
        std::fs::create_dir_all(l.join("tylko_lewy/w_srodku")).unwrap();
        touch(&l.join("same.txt"), "abc", 1_000_000);
        touch(&r.join("same.txt"), "abc", 1_000_001);
        touch(&l.join("wspólny/nowy.txt"), "a", 2_000_000);
        touch(&r.join("wspólny/nowy.txt"), "a", 1_000_000);
        touch(&l.join("size.txt"), "a", 1_000_000);
        touch(&r.join("size.txt"), "abc", 1_000_000);
        touch(&r.join("prawy.txt"), "x", 1_000_000);
        let diffs = compare_dirs(&l, &r, &CancelToken::new());
        let got: Vec<(String, DiffKind, bool)> =
            diffs.iter().map(|x| (x.rel.to_string_lossy().replace('\\', "/"), x.kind, x.is_dir)).collect();
        assert_eq!(
            got,
            [
                ("prawy.txt".to_string(), DiffKind::OnlyRight, false),
                ("size.txt".to_string(), DiffKind::Different, false),
                ("tylko_lewy".to_string(), DiffKind::OnlyLeft, true),
                ("wspólny/nowy.txt".to_string(), DiffKind::NewerLeft, false),
            ]
        );
    }
}
