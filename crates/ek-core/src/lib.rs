//! Platform-independent logic of Eksplorator.
pub const APP_NAME: &str = "Eksplorator";

pub mod cancel;
pub mod entry;
pub mod filter;
pub mod jobs;
pub mod names;
pub mod nav;
pub mod sort;

pub use cancel::CancelToken;
pub use entry::{Entry, EntryKind};
pub use filter::filter_entries;
pub use jobs::{volume_key, FileOpBackend, JobEvent, JobQueue, Op, OpKind, StdBackend};
pub use names::{unique_name, validate_name, NameError};
pub use nav::{parent, History, RecentList, Selection, Tab, Tabs};
pub use sort::{natural_cmp, sort_entries, SortKey, SortSpec};
