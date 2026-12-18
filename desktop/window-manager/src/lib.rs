//! Window management model.
//!
//! This crate holds the *state and rules* of window management: where
//! windows are, which one has focus, which virtual desktop they live on, how
//! snap layouts tile the screen and how an overview (Mission Control style)
//! arranges thumbnails. It does not talk to a display server; a compositor
//! drives it and draws the result.

pub mod geometry;
pub mod manager;
pub mod snap;

pub use geometry::Rect;
pub use manager::{Window, WindowId, WindowManager, WindowState, WmError};
pub use snap::{zone_at_point, SnapZone};
