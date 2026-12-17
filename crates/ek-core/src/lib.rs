//! Platform-independent logic of Eksplorator.
pub const APP_NAME: &str = "Eksplorator";

pub mod cancel;
pub mod entry;
pub mod settings;
pub mod sort;

pub use cancel::CancelToken;
pub use entry::{Entry, EntryKind};
pub use sort::{natural_cmp, sort_entries, SortKey, SortSpec};
pub mod listing;
pub use listing::{list_dir, long_path, ListEvent};
pub mod sizes;
pub use sizes::{DriveKind, Priority, SizeEngine, SizePolicy, SizeState};
