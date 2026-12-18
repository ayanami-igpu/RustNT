//! Desktop shell models.
//!
//! Each module holds the state and rules of one shell component. Nothing here
//! draws pixels or talks to a display server: a compositor (Phase 2 follow-up)
//! feeds events in, reads state out and renders it with the active theme.
//!
//! - [`pinned`]: ordered pinned-app lists with drag-and-drop reordering
//! - [`taskbar`]: taskbar items, click behavior and panel placement
//! - [`dock`]: dock layout with pointer magnification
//! - [`start_menu`]: pinned, recent and categorized applications
//! - [`notifications`]: notification center with do-not-disturb
//! - [`quick_settings`]: toggles and sliders with their interactions
//! - [`auth`]: lock screen and login manager with brute-force throttling

pub mod auth;
pub mod dock;
pub mod error;
pub mod notifications;
pub mod pinned;
pub mod quick_settings;
pub mod start_menu;
pub mod taskbar;

pub use error::ShellError;
pub use pinned::PinnedApps;
