//! Platform-independent logic of Eksplorator.
pub const APP_NAME: &str = "Eksplorator";
/// Name shown to people (window title, installer, menus). `APP_NAME` stays the
/// folder name for settings, so existing settings are kept.
pub const DISPLAY_NAME: &str = "Sol Explorer";

pub mod archive;
pub mod cancel;
pub mod compare;
pub mod conflict;
pub mod cut;
pub mod deep;
pub mod dual;
pub mod dupes;
pub mod entry;
pub mod filter;
pub mod fmt;
pub mod grid;
pub mod group;
pub mod jobs;
pub mod listing;
pub mod labels;
pub mod lru;
pub mod marquee;
pub mod preview;
pub mod rename;
pub mod names;
pub mod nav;
pub mod search;
pub mod settings;
pub mod sizes;
pub mod sort;
pub mod view;
pub mod tree;
pub mod organize;
pub mod session;
pub mod treemap;
pub mod undo;
pub mod update;
pub mod viewmode;
pub mod virt;

pub use cancel::CancelToken;
pub use entry::{Entry, EntryKind};
pub use filter::filter_entries;
pub use fmt::{format_size, size_state_text};
pub use jobs::{affected_dirs, volume_key, FileOpBackend, JobEvent, JobQueue, Op, OpKind, StdBackend};
pub use listing::{list_dir, long_path, ListEvent};
pub use names::{conflicts, replace_destroys_source, unique_name, validate_name, NameError};
pub use nav::{parent, History, RecentList, Selection, Tab, Tabs};
pub use sizes::{DriveKind, Priority, SizeEngine, SizePolicy, SizeState};
pub use sort::{natural_cmp, sort_entries, SortKey, SortSpec};
pub use view::visible_indices;
pub use viewmode::{default_group_for, GroupBy, ViewLevel};
pub use group::{group_rows, kind_label, Row};
pub use grid::Line;
pub use lru::Lru;
