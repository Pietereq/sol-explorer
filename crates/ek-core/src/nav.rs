//! Navigation history, tabs, path-keyed selection and recent folders.
use crate::entry::Entry;
use crate::sort::SortSpec;
use indexmap::IndexSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Back/forward history of one tab. Always has a current location.
#[derive(Debug, Clone)]
pub struct History {
    entries: Vec<PathBuf>,
    pos: usize,
}

impl History {
    pub fn new(start: PathBuf) -> Self {
        History { entries: vec![start], pos: 0 }
    }
    /// Go to `p`, dropping any forward history. Navigating to the current
    /// location is a no-op.
    pub fn navigate(&mut self, p: PathBuf) {
        if self.current() == p.as_path() {
            return;
        }
        self.entries.truncate(self.pos + 1);
        self.entries.push(p);
        self.pos = self.entries.len() - 1;
    }
    pub fn back(&mut self) -> Option<&Path> {
        if !self.can_back() {
            return None;
        }
        self.pos -= 1;
        Some(self.current())
    }
    pub fn forward(&mut self) -> Option<&Path> {
        if !self.can_forward() {
            return None;
        }
        self.pos += 1;
        Some(self.current())
    }
    pub fn current(&self) -> &Path {
        &self.entries[self.pos]
    }
    pub fn can_back(&self) -> bool {
        self.pos > 0
    }
    pub fn can_forward(&self) -> bool {
        self.pos + 1 < self.entries.len()
    }
}

/// Parent folder; `None` for a drive/filesystem root (the UI shows "This PC").
pub fn parent(p: &Path) -> Option<PathBuf> {
    use crate::virt::Virtual;
    if let Some(v) = Virtual::parse(p) {
        return match v {
            Virtual::Archive(f, inner) if inner.is_empty() => f.parent().map(Path::to_path_buf),
            Virtual::Archive(f, inner) => Some(Virtual::Archive(f, inner.rsplit_once('/').map(|(a, _)| a.to_string()).unwrap_or_default()).to_path()),
            Virtual::Duplicates(d) | Virtual::Compare(d, _) => Some(d),
            Virtual::Search(_, d) if !d.as_os_str().is_empty() => Some(d),
            _ => None,
        };
    }
    p.parent().filter(|x| !x.as_os_str().is_empty()).map(Path::to_path_buf)
}

/// Selection keyed by path, so it survives re-sorting, filtering and
/// entries appearing/disappearing (never by index).
#[derive(Debug, Clone, Default)]
pub struct Selection {
    paths: IndexSet<Arc<Path>>,
    anchor: Option<Arc<Path>>,
}

impl Selection {
    pub fn select_only(&mut self, p: Arc<Path>) {
        self.paths.clear();
        self.paths.insert(p.clone());
        self.anchor = Some(p);
    }
    /// Ctrl+click: flip one path; it becomes the anchor for later ranges.
    pub fn toggle(&mut self, p: Arc<Path>) {
        if !self.paths.shift_remove(&p) {
            self.paths.insert(p.clone());
        }
        self.anchor = Some(p);
    }
    /// Shift+click: select the range anchor..=target in `view` order,
    /// replacing the previous selection. Without a usable anchor (none, or no
    /// longer in the view) this behaves like `select_only(target)`. A target
    /// missing from the view leaves the selection untouched.
    pub fn extend_to(&mut self, view: &[Entry], target: &Path) {
        let Some(t) = view.iter().position(|e| &*e.path == target) else {
            return;
        };
        let a = self.anchor.as_ref().and_then(|a| view.iter().position(|e| e.path == *a));
        let Some(a) = a else {
            self.select_only(view[t].path.clone());
            return;
        };
        let (lo, hi) = if a <= t { (a, t) } else { (t, a) };
        self.paths = view[lo..=hi].iter().map(|e| e.path.clone()).collect();
    }

    /// Drop paths that are no longer in `view` (deleted, renamed, filtered out).
    pub fn retain_existing(&mut self, view: &[Entry]) {
        let present: std::collections::HashSet<&Path> = view.iter().map(|e| &*e.path).collect();
        self.paths.retain(|p| present.contains(&**p));
        if self.anchor.as_deref().is_some_and(|a| !present.contains(a)) {
            self.anchor = None;
        }
    }

    pub fn select_all(&mut self, view: &[Entry]) {
        self.paths = view.iter().map(|e| e.path.clone()).collect();
        self.anchor = view.first().map(|e| e.path.clone());
    }
    /// Whether a click opens the item: only the second click of a double click,
    /// and only when the first click of the pair landed on the same item.
    /// A third quick click (common right after a folder opens) just selects.
    pub fn is_open_click(click_count: usize, first_click_on: Option<&Path>, this: &Path, ctrl: bool, shift: bool) -> bool {
        click_count == 2 && !ctrl && !shift && first_click_on == Some(this)
    }

    /// Replace the selection (marquee drag). The anchor stays if it is still
    /// selected, otherwise it moves to the first path.
    pub fn set_paths(&mut self, paths: Vec<Arc<Path>>) {
        self.paths = paths.into_iter().collect();
        if !self.anchor.as_ref().is_some_and(|a| self.paths.contains(a)) {
            self.anchor = self.paths.first().cloned();
        }
    }
    /// True when every one of `view_len` visible items is selected.
    pub fn all_selected(&self, view_len: usize) -> bool {
        view_len > 0 && self.paths.len() >= view_len
    }
    pub fn clear(&mut self) {
        self.paths.clear();
        self.anchor = None;
    }
    pub fn contains(&self, p: &Path) -> bool {
        self.paths.contains(p)
    }
    pub fn len(&self) -> usize {
        self.paths.len()
    }
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }
    pub fn anchor(&self) -> Option<&Path> {
        self.anchor.as_deref()
    }
    /// Current view indices of selected entries (for rendering), in view order.
    pub fn indices_in(&self, view: &[Entry]) -> Vec<usize> {
        view.iter().enumerate().filter(|(_, e)| self.paths.contains(&*e.path)).map(|(i, _)| i).collect()
    }
    /// Selected paths in selection order.
    pub fn paths(&self) -> Vec<Arc<Path>> {
        self.paths.iter().cloned().collect()
    }
}

#[derive(Debug, Clone)]
pub struct Tab {
    pub id: u64,
    pub history: History,
    pub sort: SortSpec,
    pub filter: String,
    pub selection: Selection,
    pub view: crate::viewmode::ViewLevel,
    pub group: crate::viewmode::GroupBy,
}

impl Tab {
    pub fn new(id: u64, path: PathBuf) -> Self {
        Tab {
            id,
            history: History::new(path),
            sort: SortSpec::default(),
            filter: String::new(),
            selection: Selection::default(),
            view: Default::default(),
            group: Default::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Tabs {
    pub tabs: Vec<Tab>,
    pub active: usize,
    next_id: u64,
    /// Recently closed tabs, newest last, with the index they had (for Ctrl+Shift+T).
    closed: Vec<(usize, Tab)>,
}

/// How many closed tabs Ctrl+Shift+T can bring back.
pub const CLOSED_TABS_KEPT: usize = 20;

impl Tabs {
    pub fn new(start: PathBuf) -> Self {
        Tabs { tabs: vec![Tab::new(0, start)], active: 0, next_id: 1, closed: Vec::new() }
    }
    pub fn active_tab(&self) -> &Tab {
        &self.tabs[self.active]
    }
    pub fn active_tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }
    /// Open a new tab at the end and make it active.
    pub fn open(&mut self, path: PathBuf) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.tabs.push(Tab::new(id, path));
        self.active = self.tabs.len() - 1;
        id
    }
    /// Close a tab; the last remaining tab is never closed. Unknown id = no-op.
    pub fn close(&mut self, id: u64) {
        if self.tabs.len() <= 1 {
            return;
        }
        let Some(i) = self.index_of(id) else { return };
        let mut tab = self.tabs.remove(i);
        tab.selection.clear();
        self.closed.push((i, tab));
        if self.closed.len() > CLOSED_TABS_KEPT {
            self.closed.remove(0);
        }
        if i < self.active || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
    }
    /// Reopen the most recently closed tab at its old position, with its history,
    /// view and sort. Returns its new id.
    pub fn reopen_closed(&mut self) -> Option<u64> {
        let (i, mut tab) = self.closed.pop()?;
        tab.id = self.next_id;
        self.next_id += 1;
        let i = i.min(self.tabs.len());
        self.tabs.insert(i, tab);
        self.active = i;
        Some(self.tabs[i].id)
    }
    pub fn has_closed(&self) -> bool {
        !self.closed.is_empty()
    }
    /// Copy of a tab (same folder, history, view and sort) right after it; becomes active.
    pub fn duplicate(&mut self, id: u64) -> Option<u64> {
        let i = self.index_of(id)?;
        let mut tab = self.tabs[i].clone();
        tab.id = self.next_id;
        self.next_id += 1;
        tab.selection.clear();
        self.tabs.insert(i + 1, tab);
        self.active = i + 1;
        Some(self.tabs[i + 1].id)
    }
    /// Close every tab but `id` (all of them can be reopened).
    pub fn close_others(&mut self, id: u64) {
        if self.index_of(id).is_none() {
            return;
        }
        // Right to left, so reopening restores the original order.
        let others: Vec<u64> = self.tabs.iter().rev().map(|t| t.id).filter(|&t| t != id).collect();
        for o in others {
            self.close(o);
        }
        self.activate(id);
    }
    /// Take a tab out (moved to another window): not remembered as closed.
    /// The last tab cannot be taken.
    pub fn detach(&mut self, id: u64) -> Option<Tab> {
        if self.tabs.len() <= 1 {
            return None;
        }
        let i = self.index_of(id)?;
        let tab = self.tabs.remove(i);
        if i < self.active || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        Some(tab)
    }
    pub fn activate(&mut self, id: u64) {
        if let Some(i) = self.index_of(id) {
            self.active = i;
        }
    }
    fn index_of(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }
    pub fn next(&mut self) {
        self.active = (self.active + 1) % self.tabs.len();
    }
    pub fn prev(&mut self) {
        self.active = (self.active + self.tabs.len() - 1) % self.tabs.len();
    }
    /// Move the tab at index `from` to index `to` (clamped); the active tab
    /// stays the same tab. Out-of-range `from` is a no-op.
    pub fn move_tab(&mut self, from: usize, to: usize) {
        if from >= self.tabs.len() {
            return;
        }
        let active_id = self.tabs[self.active].id;
        let t = self.tabs.remove(from);
        let to = to.min(self.tabs.len());
        self.tabs.insert(to, t);
        self.activate(active_id);
    }
}

/// Recently visited folders: most recent first, no duplicates, at most 20.
#[derive(Debug, Clone, Default)]
pub struct RecentList {
    items: Vec<PathBuf>,
}

impl RecentList {
    pub const MAX: usize = 20;
    pub fn new() -> Self {
        Self::default()
    }
    pub fn push(&mut self, p: PathBuf) {
        self.items.retain(|x| *x != p);
        self.items.insert(0, p);
        self.items.truncate(Self::MAX);
    }
    pub fn remove(&mut self, p: &Path) {
        self.items.retain(|x| x != p);
    }
    pub fn items(&self) -> &[PathBuf] {
        &self.items
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entry::EntryKind;
    use crate::sort::tests::e;
    use crate::sort::{
sort_entries, SortSpec};

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }
    fn view(names: &[&str]) -> Vec<Entry> {
        names.iter().map(|n| e(n, EntryKind::File, 0)).collect()
    }
    fn path_of(v: &[Entry], name: &str) -> Arc<Path> {
        v.iter().find(|x| &*x.name == name).map(|x| x.path.clone()).expect("entry")
    }
    fn names(sel: &Selection) -> Vec<String> {
        sel.paths().iter().map(|x| x.file_name().unwrap().to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn history_back_forward_truncate() {
        let mut h = History::new(p("/a"));
        assert!(!h.can_back() && !h.can_forward());
        h.navigate(p("/b"));
        h.navigate(p("/c"));
        assert_eq!(h.back(), Some(Path::new("/b")));
        assert_eq!(h.back(), Some(Path::new("/a")));
        assert_eq!(h.back(), None);
        assert_eq!(h.current(), Path::new("/a"));
        assert_eq!(h.forward(), Some(Path::new("/b")));
        assert!(h.can_forward());
        h.navigate(p("/x"));
        assert!(!h.can_forward());
        assert_eq!(h.forward(), None);
        assert_eq!(h.current(), Path::new("/x"));
        assert_eq!(h.back(), Some(Path::new("/b")));
        // navigating to the current location does not add a history step
        h.navigate(p("/b"));
        assert_eq!(h.back(), Some(Path::new("/a")));
    }

    #[test]
    fn parent_of_virtual_folders() {
        use crate::virt::Virtual;
        let zip = std::env::temp_dir().join("a.zip");
        assert_eq!(parent(&Virtual::Archive(zip.clone(), "x/y".into()).to_path()), Some(Virtual::Archive(zip.clone(), "x".into()).to_path()));
        assert_eq!(parent(&Virtual::Archive(zip.clone(), "x".into()).to_path()), Some(Virtual::Archive(zip.clone(), String::new()).to_path()));
        assert_eq!(parent(&Virtual::Archive(zip.clone(), String::new()).to_path()), Some(std::env::temp_dir()));
        let d = std::env::temp_dir();
        assert_eq!(parent(&Virtual::Duplicates(d.clone()).to_path()), Some(d), "results go up to the folder they came from");
        assert_eq!(parent(&Virtual::Tag(crate::labels::TagColor::Red).to_path()), None);
    }

    #[test]
    fn parent_of_root_is_none() {
        #[cfg(windows)]
        {
            assert_eq!(parent(Path::new(r"C:\")), None);
            assert_eq!(parent(Path::new(r"C:\Users")), Some(p(r"C:\")));
        }
        #[cfg(unix)]
        {
            assert_eq!(parent(Path::new("/")), None);
            assert_eq!(parent(Path::new("/home")), Some(p("/")));
            assert_eq!(parent(Path::new("/home/x/")), Some(p("/home")));
        }
    }

    #[test]
    fn close_last_tab_keeps_one() {
        let mut t = Tabs::new(p("/a"));
        let first = t.tabs[0].id;
        let second = t.open(p("/b"));
        assert_eq!(t.tabs.len(), 2);
        assert_eq!(t.tabs[t.active].id, second);
        t.close(second);
        assert_eq!(t.tabs.len(), 1);
        assert_eq!(t.tabs[t.active].id, first);
        t.close(first);
        assert_eq!(t.tabs.len(), 1);
        assert_eq!(t.tabs[0].id, first);
        t.close(999); // unknown id is a no-op
        assert_eq!(t.tabs.len(), 1);
    }

    #[test]
    fn tabs_cycle_and_move() {
        let mut t = Tabs::new(p("/a"));
        let a = t.tabs[0].id;
        let b = t.open(p("/b"));
        let c = t.open(p("/c"));
        assert_ne!(a, b);
        t.next();
        assert_eq!(t.tabs[t.active].id, a);
        t.prev();
        assert_eq!(t.tabs[t.active].id, c);
        t.activate(b);
        t.move_tab(1, 0);
        assert_eq!(t.tabs.iter().map(|x| x.id).collect::<Vec<_>>(), [b, a, c]);
        assert_eq!(t.tabs[t.active].id, b);
        t.move_tab(0, 99); // out-of-range target clamps to the end
        assert_eq!(t.tabs.iter().map(|x| x.id).collect::<Vec<_>>(), [a, c, b]);
        assert_eq!(t.tabs[t.active].id, b);
        t.close(b);
        assert_eq!(t.tabs[t.active].id, c);
    }

    #[test]
    fn selection_survives_reorder() {
        let mut v = view(&["a", "b", "c"]);
        let mut s = Selection::default();
        s.select_only(path_of(&v, "b"));
        let spec = SortSpec { ascending: false, ..SortSpec::default() };
        sort_entries(&mut v, spec, &|_| None);
        assert_eq!(&*v[0].name, "c");
        s.retain_existing(&v);
        assert_eq!(names(&s), ["b"]);
    }

    #[test]
    fn selection_drops_removed() {
        let v = view(&["a", "b", "c"]);
        let mut s = Selection::default();
        s.select_only(path_of(&v, "b"));
        let v2 = view(&["a", "c"]);
        s.retain_existing(&v2);
        assert!(s.paths().is_empty());
        // extending from a vanished anchor must not panic
        s.extend_to(&v2, Path::new("/t/c"));
        assert_eq!(names(&s), ["c"]);
    }

    #[test]
    fn extend_range() {
        let v = view(&["a", "b", "c", "d"]);
        let mut s = Selection::default();
        s.select_only(path_of(&v, "a"));
        s.extend_to(&v, &path_of(&v, "c"));
        assert_eq!(names(&s), ["a", "b", "c"]);
        // re-extending from the same anchor replaces the range
        s.extend_to(&v, &path_of(&v, "b"));
        assert_eq!(names(&s), ["a", "b"]);
        s.toggle(path_of(&v, "d"));
        assert_eq!(names(&s), ["a", "b", "d"]);
        s.toggle(path_of(&v, "a"));
        assert_eq!(names(&s), ["b", "d"]);
    }

    #[test]
    fn recent_dedup_cap() {
        let mut r = RecentList::new();
        for i in 0..25 {
            r.push(p(&format!("/d{i}")));
        }
        assert_eq!(r.items().len(), 20);
        assert_eq!(r.items()[0], p("/d24"));
        r.push(p("/d10"));
        assert_eq!(r.items().len(), 20);
        assert_eq!(r.items()[0], p("/d10"));
        assert_eq!(r.items().iter().filter(|x| **x == p("/d10")).count(), 1);
    }

    #[test]
    fn set_paths_replaces_selection_and_keeps_anchor_if_still_selected() {
        let a: Arc<Path> = Arc::from(Path::new("/a"));
        let b: Arc<Path> = Arc::from(Path::new("/b"));
        let mut sel = Selection::default();
        sel.select_only(a.clone());
        sel.set_paths(vec![a.clone(), b.clone()]);
        assert_eq!(sel.paths(), vec![a.clone(), b.clone()]);
        assert_eq!(sel.anchor(), Some(&*a));
        sel.set_paths(vec![b.clone()]);
        assert_eq!(sel.anchor(), Some(&*b), "anchor falls to the first path when dropped");
        sel.set_paths(vec![]);
        assert!(sel.is_empty() && sel.anchor().is_none());
    }

    #[test]
    fn all_selected_in_view() {
        let a: Arc<Path> = Arc::from(Path::new("/a"));
        let mut sel = Selection::default();
        assert!(!sel.all_selected(0), "empty view is never 'all selected'");
        sel.select_only(a);
        assert!(sel.all_selected(1));
        assert!(!sel.all_selected(2));
    }

    #[test]
    fn only_a_real_double_click_on_one_item_opens_it() {
        let (a, b) = (Path::new("/a"), Path::new("/b"));
        assert!(Selection::is_open_click(2, Some(a), a, false, false));
        assert!(!Selection::is_open_click(1, Some(a), a, false, false));
        assert!(!Selection::is_open_click(3, Some(a), a, false, false), "third click of a burst does not open again");
        assert!(!Selection::is_open_click(2, Some(a), b, false, false), "pair split across two items");
        assert!(!Selection::is_open_click(2, None, a, false, false));
        assert!(!Selection::is_open_click(2, Some(a), a, true, false));
        assert!(!Selection::is_open_click(2, Some(a), a, false, true));
    }

    #[test]
    fn closed_tabs_come_back_where_they_were_with_their_state() {
        let mut t = Tabs::new(PathBuf::from("/a"));
        t.open(PathBuf::from("/b"));
        t.open(PathBuf::from("/c"));
        t.tabs[1].history.navigate(PathBuf::from("/b/deep"));
        t.tabs[1].view = crate::viewmode::ViewLevel::LargeIcons;
        let b = t.tabs[1].id;
        t.close(b);
        assert!(t.has_closed());
        let id = t.reopen_closed().unwrap();
        assert_eq!(t.tabs[1].id, id, "back at index 1");
        assert_ne!(id, b, "fresh id");
        assert_eq!(t.tabs[1].history.current(), Path::new("/b/deep"));
        assert!(t.tabs[1].history.can_back(), "history kept");
        assert_eq!(t.tabs[1].view, crate::viewmode::ViewLevel::LargeIcons);
        assert_eq!(t.active, 1);
        assert_eq!(t.reopen_closed(), None);
    }

    #[test]
    fn reopen_order_is_newest_first_and_bounded() {
        let mut t = Tabs::new(PathBuf::from("/0"));
        for i in 1..=(CLOSED_TABS_KEPT + 5) {
            let id = t.open(PathBuf::from(format!("/{i}")));
            t.close(id);
        }
        let first = t.reopen_closed().unwrap();
        let p = t.tabs.iter().find(|x| x.id == first).unwrap().history.current().to_path_buf();
        assert_eq!(p, PathBuf::from(format!("/{}", CLOSED_TABS_KEPT + 5)));
        let mut n = 1;
        while t.reopen_closed().is_some() {
            n += 1;
        }
        assert_eq!(n, CLOSED_TABS_KEPT);
    }

    #[test]
    fn duplicate_goes_right_after_and_copies_state() {
        let mut t = Tabs::new(PathBuf::from("/a"));
        t.open(PathBuf::from("/b"));
        let a = t.tabs[0].id;
        t.tabs[0].sort.key = crate::SortKey::Size;
        let d = t.duplicate(a).unwrap();
        assert_eq!(t.tabs[1].id, d);
        assert_eq!(t.tabs[1].history.current(), Path::new("/a"));
        assert_eq!(t.tabs[1].sort.key, crate::SortKey::Size);
        assert!(t.tabs[1].selection.is_empty(), "selection is not copied");
        assert_eq!(t.active, 1);
        assert_eq!(t.duplicate(999), None);
    }

    #[test]
    fn close_others_keeps_one_and_remembers_the_rest() {
        let mut t = Tabs::new(PathBuf::from("/a"));
        let b = t.open(PathBuf::from("/b"));
        t.open(PathBuf::from("/c"));
        t.close_others(b);
        assert_eq!(t.tabs.len(), 1);
        assert_eq!(t.tabs[0].id, b);
        assert_eq!(t.active, 0);
        t.reopen_closed();
        t.reopen_closed();
        let paths: Vec<_> = t.tabs.iter().map(|x| x.history.current().to_path_buf()).collect();
        assert_eq!(paths, [PathBuf::from("/a"), PathBuf::from("/b"), PathBuf::from("/c")]);
    }

    #[test]
    fn detach_takes_a_tab_without_remembering_it() {
        let mut t = Tabs::new(PathBuf::from("/a"));
        let b = t.open(PathBuf::from("/b"));
        let tab = t.detach(b).unwrap();
        assert_eq!(tab.history.current(), Path::new("/b"));
        assert_eq!(t.tabs.len(), 1);
        assert!(!t.has_closed());
        assert!(t.detach(t.tabs[0].id).is_none(), "last tab stays");
    }
}
