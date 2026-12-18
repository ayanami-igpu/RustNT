//! Application discovery and search.
//!
//! - [`entry`]: parses freedesktop `.desktop` files into [`AppEntry`] values
//!   and scans the standard application directories.
//! - [`search`]: fuzzy matching, a bounded file index and a combined search
//!   over applications and files (the engine behind Spotlight-style search
//!   and the Start Menu search box).

pub mod entry;
pub mod search;

pub use entry::{
    application_dirs, group_by_category, parse_desktop_entry, scan_directories, AppEntry,
    LauncherError, ScanReport,
};
pub use search::{fuzzy_score, FileEntry, FileIndex, HitKind, SearchHit, SearchIndex};
