//! In-memory index of every name under some roots. Compact: one node per item
//! (parent, name slice, size, date), names in one string. Built by walking the roots
//! with several threads; saved to disk so the next start can search at once.

use super::{Overlay, Query};
use crate::listing::read_dir_raw;
use crate::{CancelToken, EntryKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const NONE: u32 = u32::MAX;
/// Seconds from the Unix epoch to 2000-01-01 (dates are stored from there).
const EPOCH_2000: u64 = 946_684_800;
const MAGIC: &[u8; 5] = b"EKIX1";

#[derive(Clone, Copy, Debug, PartialEq)]
struct Node {
    parent: u32,
    name_off: u32,
    name_len: u16,
    dir: bool,
    size: u64,
    /// Seconds since 2000-01-01, 0 = unknown.
    mtime: u32,
}

#[derive(Debug, Default)]
pub struct NameIndex {
    nodes: Vec<Node>,
    names: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub path: PathBuf,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

fn pack_time(t: Option<SystemTime>) -> u32 {
    t.and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs().saturating_sub(EPOCH_2000).min(u32::MAX as u64) as u32)
        .unwrap_or(0)
}

fn unpack_time(s: u32) -> Option<SystemTime> {
    (s != 0).then(|| UNIX_EPOCH + Duration::from_secs(EPOCH_2000 + s as u64))
}

/// What the index would hold for `path` (links are not followed).
pub(super) fn hit_of(path: &Path) -> Option<Hit> {
    let m = std::fs::symlink_metadata(crate::long_path(path)).ok()?;
    let is_dir = m.is_dir();
    Some(Hit { path: path.to_path_buf(), is_dir, size: if is_dir { 0 } else { m.len() }, modified: m.modified().ok() })
}

/// Folders not worth descending into (system bookkeeping).
pub(super) fn skip_dir(name: &str) -> bool {
    name.eq_ignore_ascii_case("System Volume Information") || name.eq_ignore_ascii_case("$Recycle.Bin") || name == "proc" && cfg!(unix)
}

/// Nodes of one subtree built by one thread; parents are local (NONE = the subtree's top).
#[derive(Default)]
struct Chunk {
    nodes: Vec<Node>,
    names: String,
}

impl Chunk {
    fn push(&mut self, parent: u32, name: &str, dir: bool, size: u64, mtime: u32) -> u32 {
        let mut end = name.len().min(u16::MAX as usize);
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        let name = &name[..end];
        self.nodes.push(Node { parent, name_off: self.names.len() as u32, name_len: name.len() as u16, dir, size, mtime });
        self.names.push_str(name);
        (self.nodes.len() - 1) as u32
    }

    /// Walk `dir` (whose node is `parent`, local) depth first, iteratively.
    fn walk(&mut self, dir: PathBuf, parent: u32, cancel: &CancelToken, count: &AtomicUsize) {
        let mut stack = vec![(dir, parent)];
        while let Some((dir, parent)) = stack.pop() {
            if cancel.is_cancelled() {
                return;
            }
            let mut subdirs = Vec::new();
            let _ = read_dir_raw(&dir, &mut |e| {
                let name = e.name.to_string_lossy();
                let is_dir = e.kind == EntryKind::Dir;
                let id = self.push(parent, &name, is_dir, e.size, pack_time(e.modified));
                if is_dir && !e.denied && !skip_dir(&name) {
                    subdirs.push((dir.join(&e.name), id));
                }
                true
            });
            count.fetch_add(1, Ordering::Relaxed);
            stack.extend(subdirs.into_iter().rev());
        }
    }
}

impl NameIndex {
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    fn name(&self, n: &Node) -> &str {
        &self.names[n.name_off as usize..n.name_off as usize + n.name_len as usize]
    }

    fn path_of(&self, mut id: u32) -> PathBuf {
        let mut parts = Vec::new();
        while id != NONE {
            let n = &self.nodes[id as usize];
            parts.push(self.name(n));
            id = n.parent;
        }
        let mut p = PathBuf::new();
        for part in parts.iter().rev() {
            p.push(part);
        }
        p
    }

    fn append(&mut self, c: Chunk, top_parent: u32) {
        let base = self.nodes.len() as u32;
        let name_base = self.names.len() as u32;
        self.names.push_str(&c.names);
        self.nodes.extend(c.nodes.into_iter().map(|mut n| {
            n.parent = if n.parent == NONE { top_parent } else { base + n.parent };
            n.name_off += name_base;
            n
        }));
    }

    /// Index everything under `roots`, with `threads` walkers. `count` counts folders read.
    pub fn build(roots: &[PathBuf], threads: usize, cancel: &CancelToken, count: &AtomicUsize) -> NameIndex {
        let mut idx = NameIndex::default();
        // Top level of each root here; every folder below it is one unit of work.
        let mut work: Vec<(u32, PathBuf)> = Vec::new();
        for root in roots {
            if cancel.is_cancelled() {
                break;
            }
            let mut top = Chunk::default();
            top.push(NONE, &root.to_string_lossy(), true, 0, 0);
            let base = idx.nodes.len() as u32;
            let _ = read_dir_raw(root, &mut |e| {
                let name = e.name.to_string_lossy();
                let is_dir = e.kind == EntryKind::Dir;
                let id = top.push(0, &name, is_dir, e.size, pack_time(e.modified));
                if is_dir && !e.denied && !skip_dir(&name) {
                    work.push((base + id, root.join(&e.name)));
                }
                true
            });
            count.fetch_add(1, Ordering::Relaxed);
            idx.append(top, NONE);
        }
        let next = AtomicUsize::new(0);
        let done: Mutex<Vec<(u32, Chunk)>> = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..threads.max(1) {
                s.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some((parent, dir)) = work.get(i) else { break };
                        if cancel.is_cancelled() {
                            break;
                        }
                        let mut c = Chunk::default();
                        c.walk(dir.clone(), NONE, cancel, count);
                        done.lock().unwrap().push((*parent, c));
                    }
                });
            }
        });
        if cancel.is_cancelled() {
            return idx;
        }
        for (parent, c) in done.into_inner().unwrap() {
            idx.append(c, parent);
        }
        idx
    }

    /// Best matches first (exact name, then names starting with the first word, then
    /// shorter paths), at most `limit`. `scope` keeps only items inside that folder.
    pub fn search(&self, q: &Query, scope: Option<&Path>, limit: usize, now: SystemTime) -> Vec<Hit> {
        self.search_with(q, scope, limit, now, &Overlay::default())
    }

    /// [`NameIndex::search`] with the changes since the index was built.
    pub fn search_with(&self, q: &Query, scope: Option<&Path>, limit: usize, now: SystemTime, overlay: &Overlay) -> Vec<Hit> {
        if q.is_empty() {
            return Vec::new();
        }
        let phrase = q.words.join(" ");
        let first = q.words.first().map(String::as_str).unwrap_or("");
        let rank = |name: &str, dir: bool| {
            let low = name.to_lowercase();
            let stem = if dir { low.as_str() } else { low.rsplit_once('.').map_or(low.as_str(), |(a, _)| a) };
            if !phrase.is_empty() && (low == phrase || stem == phrase) {
                0u8
            } else if !first.is_empty() && low.starts_with(first) {
                1
            } else {
                2
            }
        };
        let depth = |mut id: u32| {
            let mut d = 0u16;
            while id != NONE {
                id = self.nodes[id as usize].parent;
                d += 1;
            }
            d
        };
        let roots: Vec<(usize, &str)> =
            self.nodes.iter().filter(|n| n.parent == NONE).map(|n| self.name(n)).map(|r| (Path::new(r).components().count(), r)).collect();
        // (rank, depth, name length, number, from the overlay?)
        let mut found: Vec<(u8, u16, u16, u32, bool)> = Vec::new();
        for (i, n) in self.nodes.iter().enumerate() {
            if n.parent == NONE {
                continue;
            }
            let name = self.name(n);
            if q.matches(name, n.dir, n.size, unpack_time(n.mtime), now) {
                found.push((rank(name, n.dir), depth(i as u32), n.name_len, i as u32, false));
            }
        }
        let added: Vec<&Hit> = overlay.added().collect();
        for (i, h) in added.iter().enumerate() {
            let name = h.path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
            if q.matches(&name, h.is_dir, h.size, h.modified, now) {
                let base = roots.iter().filter(|(_, r)| h.path.starts_with(r)).map(|(n, _)| *n).max().unwrap_or(1);
                let d = (h.path.components().count() + 1).saturating_sub(base) as u16;
                found.push((rank(&name, h.is_dir), d, name.len() as u16, i as u32, true));
            }
        }
        found.sort_unstable();
        let mut out = Vec::new();
        for (_, _, _, id, new) in found {
            let hit = if new {
                added[id as usize].clone()
            } else {
                let n = &self.nodes[id as usize];
                Hit { path: self.path_of(id), is_dir: n.dir, size: n.size, modified: unpack_time(n.mtime) }
            };
            if scope.is_some_and(|s| !hit.path.starts_with(s)) || (!new && overlay.hides(&hit.path)) {
                continue;
            }
            out.push(hit);
            if out.len() >= limit {
                break;
            }
        }
        out
    }

    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        use std::io::Write;
        let tmp = file.with_extension("tmp");
        {
            let mut w = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
            w.write_all(MAGIC)?;
            w.write_all(&(self.nodes.len() as u64).to_le_bytes())?;
            w.write_all(&(self.names.len() as u64).to_le_bytes())?;
            w.write_all(self.names.as_bytes())?;
            for n in &self.nodes {
                w.write_all(&n.parent.to_le_bytes())?;
                w.write_all(&n.name_off.to_le_bytes())?;
                w.write_all(&n.name_len.to_le_bytes())?;
                w.write_all(&[n.dir as u8])?;
                w.write_all(&n.size.to_le_bytes())?;
                w.write_all(&n.mtime.to_le_bytes())?;
            }
            w.flush()?;
        }
        std::fs::rename(tmp, file)
    }

    pub fn load(file: &Path) -> Option<NameIndex> {
        let data = std::fs::read(file).ok()?;
        let rest = data.strip_prefix(MAGIC.as_slice())?;
        let u64_at = |b: &[u8], i: usize| Some(u64::from_le_bytes(b.get(i..i + 8)?.try_into().ok()?));
        let count = u64_at(rest, 0)? as usize;
        let names_len = u64_at(rest, 8)? as usize;
        let names = String::from_utf8(rest.get(16..16usize.checked_add(names_len)?)?.to_vec()).ok()?;
        let body = rest.get(16 + names_len..)?;
        const REC: usize = 4 + 4 + 2 + 1 + 8 + 4;
        if body.len() != count.checked_mul(REC)? {
            return None;
        }
        let mut nodes = Vec::with_capacity(count);
        for r in body.chunks_exact(REC) {
            let n = Node {
                parent: u32::from_le_bytes(r[0..4].try_into().ok()?),
                name_off: u32::from_le_bytes(r[4..8].try_into().ok()?),
                name_len: u16::from_le_bytes(r[8..10].try_into().ok()?),
                dir: r[10] != 0,
                size: u64::from_le_bytes(r[11..19].try_into().ok()?),
                mtime: u32::from_le_bytes(r[19..23].try_into().ok()?),
            };
            let end = n.name_off as usize + n.name_len as usize;
            if end > names.len() || !names.is_char_boundary(n.name_off as usize) || !names.is_char_boundary(end) || (n.parent != NONE && n.parent as usize >= count) {
                return None;
            }
            nodes.push(n);
        }
        Some(NameIndex { nodes, names })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        for dir in ["Dokumenty/Faktury/2024", "Dokumenty/Inne", "Zdjęcia/Wakacje", "System Volume Information/x"] {
            std::fs::create_dir_all(r.join(dir)).unwrap();
        }
        std::fs::write(r.join("Dokumenty/Faktury/2024/faktura_01.pdf"), vec![0u8; 3000]).unwrap();
        std::fs::write(r.join("Dokumenty/Faktury/2024/faktura_02.PDF"), b"x").unwrap();
        std::fs::write(r.join("Dokumenty/Inne/faktura.pdf"), b"xy").unwrap();
        std::fs::write(r.join("Zdjęcia/Wakacje/IMG_0001.jpg"), b"x").unwrap();
        std::fs::write(r.join("System Volume Information/x/secret.pdf"), b"x").unwrap();
        d
    }

    fn names(hits: &[Hit]) -> Vec<String> {
        hits.iter().map(|h| h.path.file_name().unwrap().to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn builds_with_threads_and_finds_any_case() {
        let d = tree();
        let count = AtomicUsize::new(0);
        let idx = NameIndex::build(&[d.path().to_path_buf()], 3, &CancelToken::new(), &count);
        assert!(count.load(Ordering::Relaxed) >= 6);
        let now = SystemTime::now();
        let hits = idx.search(&Query::parse("faktura"), None, 100, now);
        assert_eq!(names(&hits)[0], "faktura.pdf", "the exact name comes first");
        assert_eq!(hits.len(), 3, "three files (\"Faktury\" doesn't contain \"faktura\"): {:?}", names(&hits));
        assert!(hits.iter().any(|h| h.path == d.path().join("Dokumenty/Faktury/2024/faktura_01.pdf") && h.size == 3000 && h.modified.is_some()));
        assert!(idx.search(&Query::parse("secret"), None, 10, now).is_empty(), "system folders are not walked");
        let pdfs = idx.search(&Query::parse("ext:pdf size:>1kb"), None, 10, now);
        assert_eq!(names(&pdfs), ["faktura_01.pdf"]);
        assert_eq!(idx.search(&Query::parse("faktura"), None, 2, now).len(), 2, "limit");
    }

    #[test]
    fn scope_keeps_one_folder() {
        let d = tree();
        let idx = NameIndex::build(&[d.path().to_path_buf()], 1, &CancelToken::new(), &AtomicUsize::new(0));
        let hits = idx.search(&Query::parse("faktura"), Some(&d.path().join("Dokumenty/Inne")), 100, SystemTime::now());
        assert_eq!(names(&hits), ["faktura.pdf"]);
    }

    #[test]
    fn saves_and_loads_the_same_index() {
        let d = tree();
        let idx = NameIndex::build(&[d.path().to_path_buf()], 2, &CancelToken::new(), &AtomicUsize::new(0));
        let f = d.path().join("index.bin");
        idx.save(&f).unwrap();
        let back = NameIndex::load(&f).unwrap();
        assert_eq!(back.len(), idx.len());
        let q = Query::parse("img");
        assert_eq!(back.search(&q, None, 10, SystemTime::now()), idx.search(&q, None, 10, SystemTime::now()));
        std::fs::write(&f, b"junk").unwrap();
        assert!(NameIndex::load(&f).is_none());
    }

    #[test]
    #[ignore]
    fn speed_on_this_machine() {
        let t = std::time::Instant::now();
        let idx = NameIndex::build(&[PathBuf::from("/")], 4, &CancelToken::new(), &AtomicUsize::new(0));
        let built = t.elapsed();
        let t = std::time::Instant::now();
        let hits = idx.search(&Query::parse("config"), None, 200, SystemTime::now());
        eprintln!("{} items in {built:?}, {} hits in {:?}, names {} MB", idx.len(), hits.len(), t.elapsed(), idx.names.len() >> 20);
    }

    #[test]
    fn cancel_stops_early() {
        let d = tree();
        let c = CancelToken::new();
        c.cancel();
        let idx = NameIndex::build(&[d.path().to_path_buf()], 2, &c, &AtomicUsize::new(0));
        assert!(idx.len() <= 1);
    }
}
