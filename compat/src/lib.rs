//! Compatibility layers.
//!
//! This crate plans and prepares; it does not emulate anything itself.
//! Windows programs run through Wine or Proton (with DXVK and VKD3D-Proton for
//! graphics) and there is no promise that a given program works: the
//! [`advisor`] says so when it has no data and falls back to a virtual machine
//! when a program is known not to work. Android support means running the
//! userspace inside Termux ([`termux`]); AyanamiOS does not boot on Android.
//!
//! - [`pe`]: read the architecture and type of a Windows executable
//! - [`prefix`]: Wine prefixes with their graphics settings
//! - [`runner`]: find Wine and build launch commands for Wine and Proton
//! - [`compatdb`]: per-application compatibility records
//! - [`advisor`]: choose Wine, Proton or a VM for a program
//! - [`termux`]: Termux and proot-distro setup plans and scripts
//! - [`shellquote`]: safe quoting for generated scripts

pub mod advisor;
pub mod compatdb;
pub mod pe;
pub mod prefix;
pub mod runner;
pub mod shellquote;
pub mod termux;

use std::fmt;

/// Error type shared by the compatibility modules.
#[derive(Debug)]
pub enum CompatError {
    /// A name or value failed validation.
    Invalid(String),
    /// The requested item does not exist.
    NotFound(String),
    /// The item already exists.
    AlreadyExists(String),
    /// A data file could not be parsed.
    Parse(String),
    /// A file system operation failed.
    Io(String),
}

impl fmt::Display for CompatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(message) => write!(f, "invalid value: {message}"),
            Self::NotFound(name) => write!(f, "'{name}' was not found"),
            Self::AlreadyExists(name) => write!(f, "'{name}' already exists"),
            Self::Parse(message) => write!(f, "cannot parse data: {message}"),
            Self::Io(message) => write!(f, "file system error: {message}"),
        }
    }
}

impl std::error::Error for CompatError {}

pub(crate) fn io_error(action: &str, path: &std::path::Path, error: std::io::Error) -> CompatError {
    CompatError::Io(format!("cannot {action} '{}': {error}", path.display()))
}
