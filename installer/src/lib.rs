//! Installer planning.
//!
//! Everything here produces *plans* (partition scripts, `fstab` text and
//! command lists) from validated input. Nothing touches a disk: running the
//! plan is a separate, deliberate step that needs root and removes data.
//!
//! - [`disk`]: partition layout, `sfdisk` script, `fstab`
//! - [`config`]: validated system settings
//! - [`software`]: kernel, browsers, Wine and drivers the user can choose
//! - [`plan`]: the ordered commands that install a Debian-based system

pub mod config;
pub mod disk;
pub mod exec;
pub mod hardware;
pub mod plan;
pub mod software;
pub mod wizard;

use std::fmt;

/// Installer error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallError(pub String);

impl fmt::Display for InstallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for InstallError {}

pub(crate) fn err<T>(message: impl Into<String>) -> Result<T, InstallError> {
    Err(InstallError(message.into()))
}
