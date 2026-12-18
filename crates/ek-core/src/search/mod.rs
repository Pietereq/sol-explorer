//! Instant name search over all drives (like Everything): an in-memory index of every
//! file and folder name, built in the background, and a query language with filters.
pub mod index;
pub mod query;

pub use index::{Hit, NameIndex};
pub use query::{KindFilter, Query};
