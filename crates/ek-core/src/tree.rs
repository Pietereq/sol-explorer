//! Folder tree for the sidebar. It follows the current folder: branches leading to it
//! open by themselves and close again when you leave (unless you opened them yourself).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct TreeRow {
    pub path: PathBuf,
    pub depth: usize,
    pub expanded: bool,
    /// Children are known (listed). `false` while loading or never opened.
    pub loaded: bool,
    /// Known to have no subfolders (no chevron).
    pub leaf: bool,
}

#[derive(Debug, Default)]
pub struct FolderTree {
    /// Opened by following the current folder.
    auto: HashSet<PathBuf>,
    /// Opened (or kept open) by a click.
    manual: HashSet<PathBuf>,
    /// Closed by a click while following would open it: stays closed until you leave.
    closed: HashSet<PathBuf>,
    children: HashMap<PathBuf, Vec<PathBuf>>,
}

impl FolderTree {
    pub fn is_expanded(&self, p: &Path) -> bool {
        (self.auto.contains(p) || self.manual.contains(p)) && !self.closed.contains(p)
    }

    /// Follow the current folder: open its ancestors below `root`, close other
    /// branches that were only opened by following.
    pub fn reveal(&mut self, root: &Path, current: &Path) {
        let path: HashSet<PathBuf> = current
            .ancestors()
            .skip(1)
            .take_while(|a| a.starts_with(root) && *a != root)
            .map(Path::to_path_buf)
            .collect();
        let path = if current.starts_with(root) && current != root { path } else { HashSet::new() };
        // "Closed by hand" lasts only while the current folder stays in that branch.
        self.closed.retain(|c| path.contains(c));
        self.auto = path;
    }

    /// Chevron click.
    pub fn toggle(&mut self, p: &Path) {
        if self.is_expanded(p) {
            self.manual.remove(p);
            if self.auto.contains(p) {
                self.closed.insert(p.to_path_buf());
            }
        } else {
            self.closed.remove(p);
            self.manual.insert(p.to_path_buf());
        }
    }

    pub fn set_children(&mut self, dir: &Path, mut kids: Vec<PathBuf>) {
        kids.sort_by(|a, b| crate::natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
        self.children.insert(dir.to_path_buf(), kids);
    }

    /// Forget a folder's listing (it changed); it is listed again when shown.
    pub fn invalidate(&mut self, dir: &Path) {
        self.children.remove(dir);
    }

    /// Open folders under `root` whose subfolders still have to be listed.
    pub fn needs_load(&self, root: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        if !self.children.contains_key(root) {
            out.push(root.to_path_buf());
        }
        out.extend(self.rows(root).into_iter().filter(|r| r.expanded && !r.loaded).map(|r| r.path));
        out
    }

    /// Visible rows under `root` (root itself not included), depth starting at 0.
    pub fn rows(&self, root: &Path) -> Vec<TreeRow> {
        let mut out = Vec::new();
        self.push_rows(root, 0, &mut out);
        out
    }

    fn push_rows(&self, dir: &Path, depth: usize, out: &mut Vec<TreeRow>) {
        let Some(kids) = self.children.get(dir) else { return };
        for k in kids {
            let expanded = self.is_expanded(k);
            let known = self.children.get(k);
            out.push(TreeRow {
                path: k.clone(),
                depth,
                expanded,
                loaded: known.is_some(),
                leaf: known.is_some_and(|c| c.is_empty()),
            });
            if expanded {
                self.push_rows(k, depth + 1, out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    fn tree() -> FolderTree {
        let mut t = FolderTree::default();
        t.set_children(&p("/r"), vec![p("/r/b"), p("/r/a"), p("/r/c")]);
        t.set_children(&p("/r/a"), vec![p("/r/a/x"), p("/r/a/y")]);
        t.set_children(&p("/r/a/x"), vec![]);
        t
    }

    fn shown(t: &FolderTree) -> Vec<(String, usize)> {
        t.rows(&p("/r")).into_iter().map(|r| (r.path.to_string_lossy().into_owned(), r.depth)).collect()
    }

    #[test]
    fn follows_the_current_folder_open_and_closed() {
        let mut t = tree();
        t.reveal(&p("/r"), &p("/r/a/x"));
        assert_eq!(
            shown(&t),
            [("/r/a".into(), 0), ("/r/a/x".into(), 1), ("/r/a/y".into(), 1), ("/r/b".into(), 0), ("/r/c".into(), 0)]
        );
        assert!(!t.is_expanded(&p("/r/a/x")), "the current folder itself stays closed");
        t.reveal(&p("/r"), &p("/r/b"));
        assert_eq!(shown(&t).len(), 3, "a branch opened only by following closes again");
    }

    #[test]
    fn a_branch_opened_by_hand_stays_open() {
        let mut t = tree();
        t.toggle(&p("/r/a"));
        t.reveal(&p("/r"), &p("/r/c"));
        assert!(t.is_expanded(&p("/r/a")));
        t.toggle(&p("/r/a"));
        assert!(!t.is_expanded(&p("/r/a")));
    }

    #[test]
    fn closing_the_followed_branch_sticks_until_you_leave() {
        let mut t = tree();
        t.reveal(&p("/r"), &p("/r/a/y"));
        t.toggle(&p("/r/a"));
        t.reveal(&p("/r"), &p("/r/a/y"));
        assert!(!t.is_expanded(&p("/r/a")), "refresh in the same folder doesn't reopen it");
        t.reveal(&p("/r"), &p("/r/b"));
        t.reveal(&p("/r"), &p("/r/a/x"));
        assert!(t.is_expanded(&p("/r/a")), "coming back opens it again");
    }

    #[test]
    fn rows_report_loading_and_leaves_and_need_listing() {
        let mut t = FolderTree::default();
        assert_eq!(t.needs_load(&p("/r")), [p("/r")], "the root is always listed");
        t.set_children(&p("/r"), vec![p("/r/a"), p("/r/b")]);
        t.set_children(&p("/r/b"), vec![]);
        t.toggle(&p("/r/a"));
        assert_eq!(t.needs_load(&p("/r")), [p("/r/a")]);
        let rows = t.rows(&p("/r"));
        assert!(rows[0].expanded && !rows[0].loaded && !rows[0].leaf);
        assert!(rows[1].leaf && !rows[1].expanded);
        t.invalidate(&p("/r/b"));
        assert!(!t.rows(&p("/r"))[1].leaf, "unknown again after a change");
    }
}
