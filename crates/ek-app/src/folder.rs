//! Per-tab folder state: entries, visible order, loading.
use ek_core::{CancelToken, Entry, EntryKind, Line, Row, ViewLevel};
use gpui::{ListAlignment, ListState, Task, UniformListScrollHandle, px};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct FolderView {
    pub dir: PathBuf,
    pub all: Vec<Entry>,
    /// A refresh lists into here; it replaces `all` only when complete (no flicker, scroll kept).
    pub staging: Option<Vec<Entry>>,
    pub visible: Vec<usize>,
    pub loading: bool,
    pub error: Option<String>,
    pub cancel: CancelToken,
    pub watch_cancel: Option<CancelToken>,
    pub scroll: UniformListScrollHandle,
    pub _task: Option<Task<()>>,
    pub sort_task: Option<Task<()>>,
    /// Group headers + items (positions in `visible`) when the tab groups; `None` otherwise.
    pub rows: Option<Arc<Vec<Row>>>,
    /// Bumped whenever `visible` or `rows` change (wrapped views re-flow on it).
    pub rev: u64,
    /// Scroll state of the wrapped views (list, tiles, icons), whose lines vary in height.
    pub list: ListState,
    /// What `list` was last laid out for: (rev, columns, level), and the lines of grouped rows.
    pub list_sig: (u64, usize, ViewLevel),
    pub lines: Arc<Vec<Line>>,
    pub group_task: Option<Task<()>>,
    /// Result lists: note per item, and what a slow list is doing while it loads.
    pub notes: std::collections::HashMap<Arc<Path>, String>,
    pub status: Option<String>,
}

impl FolderView {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            all: Vec::new(),
            staging: None,
            visible: Vec::new(),
            loading: true,
            error: None,
            cancel: CancelToken::new(),
            watch_cancel: None,
            scroll: UniformListScrollHandle::new(),
            _task: None,
            sort_task: None,
            rows: None,
            rev: 0,
            list: ListState::new(0, ListAlignment::Top, px(400.)),
            list_sig: (u64::MAX, 0, ViewLevel::Details),
            lines: Arc::new(Vec::new()),
            group_task: None,
            notes: Default::default(),
            status: None,
        }
    }

    pub fn is_this_pc(&self) -> bool {
        self.dir.as_os_str().is_empty()
    }

    pub fn entry(&self, visible_ix: usize) -> Option<&Entry> {
        self.visible.get(visible_ix).and_then(|&i| self.all.get(i))
    }

    pub fn visible_entries(&self) -> Vec<Entry> {
        self.visible.iter().filter_map(|&i| self.all.get(i).cloned()).collect()
    }

    /// Positions in `visible` in the order they are shown (groups reorder, collapsed hide).
    pub fn display_positions(&self) -> Vec<usize> {
        match &self.rows {
            Some(rows) => rows.iter().filter_map(|r| if let Row::Item(p) = r { Some(*p) } else { None }).collect(),
            None => (0..self.visible.len()).collect(),
        }
    }

    /// Entries in display order (for shift-click ranges and select-all).
    pub fn display_entries(&self) -> Vec<Entry> {
        match &self.rows {
            Some(_) => self.display_positions().into_iter().filter_map(|p| self.entry(p).cloned()).collect(),
            None => self.visible_entries(),
        }
    }

    pub fn position_of(&self, path: &Path) -> Option<usize> {
        self.visible.iter().position(|&i| self.all.get(i).is_some_and(|e| &*e.path == path))
    }

    pub fn stop(&mut self) {
        self.cancel.cancel();
        if let Some(w) = self.watch_cancel.take() {
            w.cancel();
        }
    }
}

impl Drop for FolderView {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Entries shown for "Ten komputer": one per drive.
pub fn drive_entries(drives: &[crate::platform::Drive]) -> Vec<Entry> {
    drives
        .iter()
        .map(|d| {
            let label = if d.label.is_empty() {
                d.root.to_string_lossy().into_owned()
            } else {
                format!("{} ({})", d.label, d.root.to_string_lossy().trim_end_matches('\\'))
            };
            Entry {
                name: label.into(),
                path: Arc::from(d.root.as_path()),
                kind: EntryKind::Dir,
                size: d.total.saturating_sub(d.free),
                modified: None,
                hidden: false,
                system: false,
                readonly: false,
                denied: false,
                ext: "".into(),
            }
        })
        .collect()
}
