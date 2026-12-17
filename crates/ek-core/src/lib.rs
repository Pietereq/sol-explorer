//! Platform-independent logic of Eksplorator.
pub const APP_NAME: &str = "Eksplorator";

pub mod entry;
pub mod sort;

pub use entry::{Entry, EntryKind};
pub use sort::{natural_cmp, sort_entries, SortKey, SortSpec};
