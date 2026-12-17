use crate::entry::Entry;
use std::cmp::Ordering;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Name,
    Size,
    Modified,
    Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortSpec {
    pub key: SortKey,
    pub ascending: bool,
    pub dirs_first: bool,
}

impl Default for SortSpec {
    fn default() -> Self {
        SortSpec { key: SortKey::Name, ascending: true, dirs_first: true }
    }
}

/// Case-insensitive comparison where runs of digits compare numerically
/// (Windows "logical" order: file1 < File2 < file10).
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut ai, mut bi) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let na: String = std::iter::from_fn(|| ai.next_if(|c| c.is_ascii_digit())).collect();
                let nb: String = std::iter::from_fn(|| bi.next_if(|c| c.is_ascii_digit())).collect();
                let ta = na.trim_start_matches('0');
                let tb = nb.trim_start_matches('0');
                let o = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(x), Some(y)) => {
                let o = x.to_lowercase().cmp(y.to_lowercase());
                if o != Ordering::Equal {
                    return o;
                }
                ai.next();
                bi.next();
            }
        }
    }
}

/// Stable sort; ties are broken by natural name order. Directories use
/// `dir_sizes` for their size (unknown = 0).
pub fn sort_entries(entries: &mut [Entry], spec: SortSpec, dir_sizes: &dyn Fn(&Path) -> Option<u64>) {
    // Snapshot sizes first: folder sizes change while sorting (background scans), and a
    // comparator that is not a total order can make `sort_by` panic.
    let sizes: Option<std::collections::HashMap<*const Path, u64>> = (spec.key == SortKey::Size).then(|| {
        entries
            .iter()
            .filter(|e| e.is_dir())
            .map(|e| (std::sync::Arc::as_ptr(&e.path), dir_sizes(&e.path).unwrap_or(0)))
            .collect()
    });
    let size_of = |e: &Entry| match &sizes {
        Some(m) if e.is_dir() => m.get(&std::sync::Arc::as_ptr(&e.path)).copied().unwrap_or(0),
        _ => e.size,
    };
    entries.sort_by(|a, b| {
        if spec.dirs_first {
            let g = b.is_dir().cmp(&a.is_dir());
            if g != Ordering::Equal {
                return g;
            }
        }
        let primary = match spec.key {
            SortKey::Name => Ordering::Equal,
            SortKey::Size => size_of(a).cmp(&size_of(b)),
            SortKey::Modified => a.modified.cmp(&b.modified),
            SortKey::Kind => a.ext.cmp(&b.ext),
        };
        let o = primary.then_with(|| natural_cmp(&a.name, &b.name));
        if spec.ascending { o } else { o.reverse() }
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::entry::EntryKind;
    use std::sync::Arc;

    pub fn e(name: &str, kind: EntryKind, size: u64) -> Entry {
        let ext = name.rsplit_once('.').map(|(_, x)| x.to_lowercase()).unwrap_or_default();
        Entry {
            name: name.into(),
            path: Arc::from(Path::new("/t").join(name).as_path()),
            kind,
            size,
            modified: None,
            hidden: false,
            system: false,
            readonly: false,
            denied: false,
            ext: ext.into(),
        }
    }
    fn names(v: &[Entry]) -> Vec<&str> {
        v.iter().map(|e| &*e.name).collect()
    }
    fn none(_: &Path) -> Option<u64> {
        None
    }

    #[test]
    fn natural_order() {
        let mut v = vec![e("file10", EntryKind::File, 0), e("File2", EntryKind::File, 0), e("file1", EntryKind::File, 0)];
        sort_entries(&mut v, SortSpec::default(), &none);
        assert_eq!(names(&v), ["file1", "File2", "file10"]);
    }

    #[test]
    fn dirs_first() {
        let mut v = vec![e("a", EntryKind::File, 0), e("z", EntryKind::Dir, 0)];
        sort_entries(&mut v, SortSpec::default(), &none);
        assert_eq!(names(&v), ["z", "a"]);
        let spec = SortSpec { dirs_first: false, ..SortSpec::default() };
        sort_entries(&mut v, spec, &none);
        assert_eq!(names(&v), ["a", "z"]);
    }

    #[test]
    fn size_sort_uses_dir_sizes() {
        let mut v = vec![
            e("big", EntryKind::File, 900),
            e("d", EntryKind::Dir, 0),
            e("small", EntryKind::File, 100),
            e("unknown", EntryKind::Dir, 0),
        ];
        let spec = SortSpec { key: SortKey::Size, ascending: true, dirs_first: false };
        let sizes = |p: &Path| if p.ends_with("d") { Some(500) } else { None };
        sort_entries(&mut v, spec, &sizes);
        assert_eq!(names(&v), ["unknown", "small", "d", "big"]);
    }

    #[test]
    fn dir_sizes_queried_once_per_dir() {
        // Sizes change while a sort runs (background workers); the comparator must see
        // one snapshot, otherwise sort_by can panic on a non-total order.
        use std::cell::Cell;
        let calls = Cell::new(0u32);
        let mut v: Vec<Entry> = (0..200).map(|i| e(&format!("d{i}"), EntryKind::Dir, 0)).collect();
        let spec = SortSpec { key: SortKey::Size, ascending: true, dirs_first: true };
        let sizes = |_: &Path| {
            calls.set(calls.get() + 1);
            Some(calls.get() as u64 % 7)
        };
        sort_entries(&mut v, spec, &sizes);
        assert_eq!(calls.get(), 200);
    }

    #[test]
    fn descending_reverses_within_groups() {
        let mut v = vec![e("a", EntryKind::File, 0), e("b", EntryKind::File, 0), e("x", EntryKind::Dir, 0), e("y", EntryKind::Dir, 0)];
        let spec = SortSpec { ascending: false, ..SortSpec::default() };
        sort_entries(&mut v, spec, &none);
        assert_eq!(names(&v), ["y", "x", "b", "a"]);
    }
}
