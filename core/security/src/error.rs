//! Error type for the security crate.

use std::fmt;
use std::io;

use crate::permissions::Capability;

/// Errors produced by security operations.
#[derive(Debug)]
pub enum SecurityError {
    /// The capability has not been granted.
    PermissionDenied(Capability),
    /// The capability was never requested by the application.
    NotRequested(Capability),
    /// The capability name is not known.
    UnknownCapability(String),
    /// A sandbox path is not absolute, contains `..`, or is not UTF-8.
    InvalidPath(String),
    /// A checksum is not 64 hexadecimal characters.
    InvalidChecksum(String),
    /// The computed checksum differs from the expected one.
    ChecksumMismatch {
        /// Expected lowercase hex digest.
        expected: String,
        /// Computed lowercase hex digest.
        actual: String,
    },
    /// Reading a file failed.
    Io(io::Error),
}

impl fmt::Display for SecurityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PermissionDenied(capability) => {
                write!(f, "permission '{capability}' has not been granted")
            }
            Self::NotRequested(capability) => {
                write!(
                    f,
                    "permission '{capability}' was not requested by the application"
                )
            }
            Self::UnknownCapability(name) => write!(f, "unknown permission '{name}'"),
            Self::InvalidPath(path) => write!(
                f,
                "invalid sandbox path '{path}': must be absolute, UTF-8 and free of '..'"
            ),
            Self::InvalidChecksum(text) => {
                write!(
                    f,
                    "invalid SHA-256 checksum '{text}': expected 64 hex characters"
                )
            }
            Self::ChecksumMismatch { expected, actual } => {
                write!(
                    f,
                    "checksum mismatch: expected {expected}, computed {actual}"
                )
            }
            Self::Io(error) => write!(f, "I/O error: {error}"),
        }
    }
}

impl std::error::Error for SecurityError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for SecurityError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}
