//! Instant name search over all drives (like Everything): an in-memory index of every
//! file and folder name, built in the background and kept current by an overlay of
//! changes, and a query language with filters.
pub mod index;
pub mod overlay;
pub mod query;

pub use index::{Hit, NameIndex};
pub use overlay::{Change, Overlay};
pub use query::{KindFilter, Query};
