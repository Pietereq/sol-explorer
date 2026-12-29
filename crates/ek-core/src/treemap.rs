//! What takes the space in a folder: a size tree and the "squarified" treemap layout.

use crate::listing::read_dir_raw;
use crate::{CancelToken, EntryKind};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Files below this are summed into one "other files" block per folder, so the
/// tree of a whole disk stays small.
const OWN_BLOCK: u64 = 4 << 20;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    pub name: String,
    pub size: u64,
    pub is_dir: bool,
    /// The sum of the small files; it has no path of its own.
    pub rest: bool,
    /// Biggest first.
    pub children: Vec<Node>,
}

impl Node {
    pub fn dir(name: String, mut children: Vec<Node>) -> Node {
        children.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name)));
        let size = children.iter().map(|c| c.size).sum();
        Node { name, size, is_dir: true, rest: false, children }
    }

    /// The node reached by following child names.
    pub fn at(&self, path: &[String]) -> Option<&Node> {
        path.iter().try_fold(self, |n, name| n.children.iter().find(|c| c.is_dir && c.name == *name))
    }
}

/// Size tree of one folder. Links are not followed. `files_seen` is for progress.
pub fn scan(dir: &Path, name: String, cancel: &CancelToken, files_seen: &AtomicUsize) -> Node {
    let mut children = Vec::new();
    let mut dirs = Vec::new();
    let (mut rest, mut rest_n) = (0u64, 0usize);
    let _ = read_dir_raw(dir, &mut |e| {
        match e.kind {
            EntryKind::Dir if !e.denied => dirs.push(e.name.clone()),
            EntryKind::File => {
                files_seen.fetch_add(1, Ordering::Relaxed);
                if e.size >= OWN_BLOCK {
                    children.push(Node { name: e.name.to_string_lossy().into_owned(), size: e.size, ..Node::default() });
                } else {
                    rest += e.size;
                    rest_n += 1;
                }
            }
            _ => {}
        }
        !cancel.is_cancelled()
    });
    for d in dirs {
        if cancel.is_cancelled() {
            break;
        }
        children.push(scan(&dir.join(&d), d.to_string_lossy().into_owned(), cancel, files_seen));
    }
    if rest > 0 {
        children.push(Node { name: crate::trf!("Małe pliki ({rest_n})", "Small files ({rest_n})"), size: rest, rest: true, ..Node::default() });
    }
    Node::dir(name, children)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Rectangles with areas proportional to `sizes` (biggest first) filling `w`×`h`,
/// kept as close to squares as possible (Bruls, Huizing, van Wijk).
pub fn squarify(sizes: &[u64], w: f32, h: f32) -> Vec<Rect> {
    let total: f64 = sizes.iter().map(|&s| s as f64).sum();
    let mut out = vec![Rect::default(); sizes.len()];
    if total <= 0.0 || w <= 0.0 || h <= 0.0 {
        return out;
    }
    let scale = f64::from(w) * f64::from(h) / total;
    let areas: Vec<f64> = sizes.iter().map(|&s| s as f64 * scale).collect();
    let (mut x, mut y, mut w, mut h) = (0f64, 0f64, f64::from(w), f64::from(h));
    let mut start = 0;
    while start < areas.len() {
        let side = w.min(h);
        // Worst aspect ratio of a row holding areas[start..end].
        let worst = |end: usize| {
            let row = &areas[start..end];
            let sum: f64 = row.iter().sum();
            let max = row.iter().cloned().fold(0.0, f64::max);
            let min = row.iter().cloned().fold(f64::MAX, f64::min);
            (side * side * max / (sum * sum)).max(sum * sum / (side * side * min))
        };
        let mut end = start + 1;
        while end < areas.len() && areas[end] > 0.0 && worst(end + 1) <= worst(end) {
            end += 1;
        }
        let sum: f64 = areas[start..end].iter().sum();
        if sum <= 0.0 || side <= 0.0 {
            break;
        }
        let thick = sum / side;
        let mut at = 0.0;
        for i in start..end {
            let len = areas[i] / thick;
            out[i] = if w >= h {
                Rect { x: x as f32, y: (y + at) as f32, w: thick as f32, h: len as f32 }
            } else {
                Rect { x: (x + at) as f32, y: y as f32, w: len as f32, h: thick as f32 }
            };
            at += len;
        }
        if w >= h {
            x += thick;
            w -= thick;
        } else {
            y += thick;
            h -= thick;
        }
        start = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn areas_match_sizes_and_stay_inside() {
        let sizes = [600, 500, 200, 100, 50, 50, 1];
        let rects = squarify(&sizes, 800.0, 400.0);
        let total: u64 = sizes.iter().sum();
        for (r, s) in rects.iter().zip(sizes) {
            let want = 800.0 * 400.0 * s as f32 / total as f32;
            assert!((r.w * r.h - want).abs() < 1.0, "{r:?} {want}");
            assert!(r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= 800.5 && r.y + r.h <= 400.5, "{r:?}");
        }
        assert!(squarify(&[], 10.0, 10.0).is_empty());
        assert_eq!(squarify(&[0, 0], 10.0, 10.0), [Rect::default(); 2]);
    }

    #[test]
    fn scans_folder_sizes() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("big/sub")).unwrap();
        std::fs::write(d.path().join("big/sub/a.bin"), vec![0u8; 5 << 20]).unwrap();
        std::fs::write(d.path().join("small.txt"), "12345").unwrap();
        let seen = AtomicUsize::new(0);
        let n = scan(d.path(), "root".into(), &CancelToken::new(), &seen);
        assert_eq!(n.size, (5 << 20) + 5);
        assert_eq!(n.children[0].name, "big", "biggest first");
        assert!(n.children[1].rest);
        assert_eq!(n.at(&["big".into(), "sub".into()]).unwrap().children[0].name, "a.bin");
        assert_eq!(seen.load(Ordering::Relaxed), 2);
    }
}
