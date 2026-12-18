//! Error type for the shell crate.

use std::fmt;

use rustnt_settings::SettingsError;
use rustnt_wm::WmError;

/// Errors produced by shell components.
#[derive(Debug)]
pub enum ShellError {
    /// A window management operation failed.
    Wm(WmError),
    /// A settings operation failed.
    Settings(SettingsError),
    /// No notification has this id.
    UnknownNotification(u64),
    /// A list index is out of range.
    InvalidIndex {
        /// The rejected index.
        index: usize,
        /// The length of the list.
        len: usize,
    },
    /// The setting key is not handled by this component.
    UnsupportedKey(String),
}

impl fmt::Display for ShellError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Wm(error) => write!(f, "{error}"),
            Self::Settings(error) => write!(f, "{error}"),
            Self::UnknownNotification(id) => write!(f, "unknown notification {id}"),
            Self::InvalidIndex { index, len } => {
                write!(f, "index {index} is out of range for a list of {len}")
            }
            Self::UnsupportedKey(key) => write!(f, "setting '{key}' is not a quick setting"),
        }
    }
}

impl std::error::Error for ShellError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Wm(error) => Some(error),
            Self::Settings(error) => Some(error),
            _ => None,
        }
    }
}

impl From<WmError> for ShellError {
    fn from(error: WmError) -> Self {
        Self::Wm(error)
    }
}

impl From<SettingsError> for ShellError {
    fn from(error: SettingsError) -> Self {
        Self::Settings(error)
    }
}
