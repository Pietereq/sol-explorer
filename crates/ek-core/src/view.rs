//! Which entries of a folder are shown, and in what order.
use crate::entry::Entry;
use crate::filter::filter_entries;
use crate::sort::{sort_entries, SortSpec};
use std::path::Path;
use std::sync::Arc;

/// Indices into `all` after hiding (hidden/system unless `show_hidden`), filtering and sorting.
pub fn visible_indices(
    all: &[Entry],
    filter: &str,
    show_hidden: bool,
    sort: SortSpec,
    dir_sizes: &dyn Fn(&Path) -> Option<u64>,
) -> Vec<usize> {
    let mut idx: Vec<usize> = filter_entries(all, filter)
        .into_iter()
        .filter(|&i| show_hidden || !(all[i].hidden || all[i].system))
        .collect();
    // Sort a lightweight copy (entries are Arc-backed), then map back to indices.
    let mut entries: Vec<Entry> = idx.iter().map(|&i| all[i].clone()).collect();
    let order: std::collections::HashMap<*const Path, usize> =
        idx.iter().map(|&i| (Arc::as_ptr(&all[i].path), i)).collect();
    sort_entries(&mut entries, sort, dir_sizes);
    idx = entries.iter().map(|e| order[&Arc::as_ptr(&e.path)]).collect();
    idx
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entry::EntryKind;
    use crate::sort::tests::e;

    fn none(_: &Path) -> Option<u64> {
        None
    }

    #[test]
    fn hides_hidden_unless_enabled() {
        let mut h = e("secret", EntryKind::File, 0);
        h.hidden = true;
        let mut s = e("sys", EntryKind::File, 0);
        s.system = true;
        let all = vec![e("b", EntryKind::File, 0), h, s, e("a", EntryKind::File, 0)];
        assert_eq!(visible_indices(&all, "", false, SortSpec::default(), &none), vec![3, 0]);
        assert_eq!(visible_indices(&all, "", true, SortSpec::default(), &none).len(), 4);
    }

    #[test]
    fn filters_then_sorts() {
        let all = vec![e("zeta.rs", EntryKind::File, 0), e("alpha.rs", EntryKind::File, 0), e("notes.txt", EntryKind::File, 0)];
        assert_eq!(visible_indices(&all, "*.rs", false, SortSpec::default(), &none), vec![1, 0]);
    }
}
