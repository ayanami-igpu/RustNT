//! Error type for system information.

use std::fmt;
use std::io;

use rustnt_memory::MemoryError;

/// Errors produced while collecting system information.
#[derive(Debug)]
pub enum SystemError {
    /// Reading a system file failed.
    Io {
        /// File that could not be read.
        path: String,
        /// Underlying error.
        source: io::Error,
    },
    /// A system file did not have the expected format.
    Parse {
        /// What was being parsed.
        what: &'static str,
        /// Details about the problem.
        detail: String,
    },
    /// Memory statistics failed.
    Memory(MemoryError),
}

impl fmt::Display for SystemError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(f, "cannot read {path}: {source}"),
            Self::Parse { what, detail } => write!(f, "cannot parse {what}: {detail}"),
            Self::Memory(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for SystemError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Memory(error) => Some(error),
            Self::Parse { .. } => None,
        }
    }
}

impl From<MemoryError> for SystemError {
    fn from(error: MemoryError) -> Self {
        Self::Memory(error)
    }
}
