//! Platform-independent logic of Eksplorator.
pub const APP_NAME: &str = "Eksplorator";

pub mod cancel;
pub mod entry;
pub mod filter;
pub mod fmt;
pub mod grid;
pub mod group;
pub mod jobs;
pub mod listing;
pub mod lru;
pub mod marquee;
pub mod preview;
pub mod rename;
pub mod names;
pub mod nav;
pub mod settings;
pub mod sizes;
pub mod sort;
pub mod view;
pub mod viewmode;

pub use cancel::CancelToken;
pub use entry::{Entry, EntryKind};
pub use filter::filter_entries;
pub use fmt::{format_size, size_state_text};
pub use jobs::{affected_dirs, volume_key, FileOpBackend, JobEvent, JobQueue, Op, OpKind, StdBackend};
pub use listing::{list_dir, long_path, ListEvent};
pub use names::{conflicts, unique_name, validate_name, NameError};
pub use nav::{parent, History, RecentList, Selection, Tab, Tabs};
pub use sizes::{DriveKind, Priority, SizeEngine, SizePolicy, SizeState};
pub use sort::{natural_cmp, sort_entries, SortKey, SortSpec};
pub use view::visible_indices;
pub use viewmode::{default_group_for, GroupBy, ViewLevel};
pub use group::{group_rows, kind_label, Row};
pub use grid::Line;
pub use lru::Lru;
