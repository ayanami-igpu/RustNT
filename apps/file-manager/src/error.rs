//! Error type for the file manager engine.

use std::fmt;
use std::io;
use std::path::PathBuf;

/// Errors produced by file operations.
#[derive(Debug)]
pub enum FmError {
    /// An I/O operation failed.
    Io {
        /// What was being done.
        action: &'static str,
        /// The path involved.
        path: PathBuf,
        /// The underlying error.
        source: io::Error,
    },
    /// The path does not exist.
    NotFound(PathBuf),
    /// The target already exists.
    AlreadyExists(PathBuf),
    /// The name is empty, `.`, `..` or contains a path separator or NUL.
    InvalidName(String),
    /// A folder cannot be copied or moved into itself.
    IntoItself(PathBuf),
    /// The item is not in the trash.
    NotInTrash(String),
}

impl FmError {
    pub(crate) fn io(action: &'static str, path: impl Into<PathBuf>, source: io::Error) -> Self {
        Self::Io {
            action,
            path: path.into(),
            source,
        }
    }
}

impl fmt::Display for FmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io {
                action,
                path,
                source,
            } => write!(f, "cannot {action} '{}': {source}", path.display()),
            Self::NotFound(path) => write!(f, "'{}' does not exist", path.display()),
            Self::AlreadyExists(path) => write!(f, "'{}' already exists", path.display()),
            Self::InvalidName(name) => write!(f, "'{name}' is not a valid file name"),
            Self::IntoItself(path) => {
                write!(f, "cannot place '{}' inside itself", path.display())
            }
            Self::NotInTrash(name) => write!(f, "'{name}' is not in the trash"),
        }
    }
}

impl std::error::Error for FmError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}
