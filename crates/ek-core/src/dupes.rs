//! Duplicate files: same size, then same first 64 KB, then same whole content.

use crate::listing::read_dir_raw;
use crate::{CancelToken, EntryKind};
use std::collections::HashMap;
use std::hash::Hasher;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone, Debug, PartialEq)]
pub struct DupGroup {
    pub size: u64,
    pub files: Vec<PathBuf>,
}

impl DupGroup {
    /// Space freed by keeping one copy.
    pub fn wasted(&self) -> u64 {
        self.size * (self.files.len() as u64 - 1)
    }
}

const HEAD: u64 = 64 * 1024;

fn hash_file(p: &Path, limit: Option<u64>, cancel: &CancelToken) -> Option<u64> {
    let f = std::fs::File::open(crate::listing::long_path(p)).ok()?;
    let mut r: Box<dyn Read> = match limit {
        Some(n) => Box::new(f.take(n)),
        None => Box::new(f),
    };
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        if cancel.is_cancelled() {
            return None;
        }
        let n = r.read(&mut buf).ok()?;
        if n == 0 {
            return Some(h.finish());
        }
        h.write(&buf[..n]);
    }
}

/// Kept only in the cloud (OneDrive and the like): reading it would download it.
fn cloud_only(p: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // OFFLINE, RECALL_ON_OPEN, RECALL_ON_DATA_ACCESS.
        const CLOUD: u32 = 0x1000 | 0x0004_0000 | 0x0040_0000;
        std::fs::symlink_metadata(crate::listing::long_path(p)).is_ok_and(|m| m.file_attributes() & CLOUD != 0)
    }
    #[cfg(not(windows))]
    {
        let _ = p;
        false
    }
}

/// Split each group by `key`, keeping groups that still have two or more files.
fn refine(groups: Vec<Vec<PathBuf>>, key: impl Fn(&Path) -> Option<u64>) -> Vec<Vec<PathBuf>> {
    let mut out = Vec::new();
    for g in groups {
        let mut by: HashMap<u64, Vec<PathBuf>> = HashMap::new();
        for p in g {
            if let Some(k) = key(&p) {
                by.entry(k).or_default().push(p);
            }
        }
        out.extend(by.into_values().filter(|v| v.len() > 1));
    }
    out
}

/// Groups of identical files under `root`, biggest waste first. `files_seen` counts
/// the files looked at (for progress).
pub fn find_duplicates(root: &Path, cancel: &CancelToken, files_seen: &AtomicUsize) -> Vec<DupGroup> {
    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if cancel.is_cancelled() {
            return Vec::new();
        }
        let _ = read_dir_raw(&dir, &mut |e| {
            let p = dir.join(&e.name);
            match e.kind {
                EntryKind::Dir if !e.denied => stack.push(p),
                EntryKind::File => {
                    files_seen.fetch_add(1, Ordering::Relaxed);
                    if e.size > 0 {
                        by_size.entry(e.size).or_default().push(p);
                    }
                }
                _ => {}
            }
            true
        });
    }
    let groups: Vec<Vec<PathBuf>> = by_size
        .into_values()
        .filter(|v| v.len() > 1)
        .map(|v| v.into_iter().filter(|p| !cloud_only(p)).collect::<Vec<_>>())
        .filter(|v| v.len() > 1)
        .collect();
    let groups = refine(groups, |p| hash_file(p, Some(HEAD), cancel));
    let groups = refine(groups, |p| {
        // Files no bigger than the head are already fully compared.
        let size = std::fs::metadata(crate::listing::long_path(p)).ok()?.len();
        if size <= HEAD { Some(0) } else { hash_file(p, None, cancel) }
    });
    if cancel.is_cancelled() {
        return Vec::new();
    }
    let mut out: Vec<DupGroup> = groups
        .into_iter()
        .map(|mut files| {
            files.sort();
            let size = std::fs::metadata(crate::listing::long_path(&files[0])).map(|m| m.len()).unwrap_or(0);
            DupGroup { size, files }
        })
        .collect();
    out.sort_by(|a, b| b.wasted().cmp(&a.wasted()).then_with(|| a.files.cmp(&b.files)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_identical_files_only() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        std::fs::create_dir_all(r.join("a/b")).unwrap();
        let big: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let mut other = big.clone();
        *other.last_mut().unwrap() ^= 1; // same size and same first 64 KB, different end
        std::fs::write(r.join("x.bin"), &big).unwrap();
        std::fs::write(r.join("a/x kopia.bin"), &big).unwrap();
        std::fs::write(r.join("a/b/x.bin"), &big).unwrap();
        std::fs::write(r.join("a/podobny.bin"), &other).unwrap();
        std::fs::write(r.join("t1.txt"), "hej").unwrap();
        std::fs::write(r.join("a/t2.txt"), "hej").unwrap();
        std::fs::write(r.join("a/t3.txt"), "hey").unwrap();
        std::fs::write(r.join("pusty1"), "").unwrap();
        std::fs::write(r.join("a/pusty2"), "").unwrap();
        let seen = AtomicUsize::new(0);
        let g = find_duplicates(r, &CancelToken::new(), &seen);
        assert_eq!(seen.load(Ordering::Relaxed), 9);
        assert_eq!(g.len(), 2, "{g:?}");
        assert_eq!((g[0].size, g[0].files.len()), (200_000, 3), "biggest waste first");
        assert_eq!(g[0].wasted(), 400_000);
        let mut small: Vec<String> = g[1].files.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        small.sort();
        assert_eq!(small, ["t1.txt", "t2.txt"], "empty files are not duplicates worth showing");
    }
}
