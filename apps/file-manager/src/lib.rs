//! File manager engine.
//!
//! - [`listing`]: directory listing, sorting and natural name order
//! - [`ops`]: copy, move, rename and create with conflict-safe names
//! - [`trash`]: freedesktop.org-style trash that can restore files
//! - [`search`]: bounded recursive name search

pub mod error;
pub mod listing;
pub mod ops;
pub mod search;
pub mod trash;

pub use error::FmError;
pub use listing::{list_dir, Entry, Kind, SortKey, SortOrder};
