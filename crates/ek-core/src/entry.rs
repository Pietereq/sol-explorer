use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Dir,
    Link,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: Arc<str>,
    pub path: Arc<Path>,
    pub kind: EntryKind,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub hidden: bool,
    pub system: bool,
    pub readonly: bool,
    pub denied: bool,
    /// lowercase, without the dot
    pub ext: Arc<str>,
}

impl Entry {
    pub fn is_dir(&self) -> bool {
        self.kind == EntryKind::Dir
    }
}
