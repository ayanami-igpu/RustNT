//! NT compatibility core for RustNT.
//!
//! This crate is the technical heart of Windows application support in
//! AyanamiOS. Its design follows a deliberate split:
//!
//! - **Ported concepts (~50%)** follow the algorithms and encodings of the
//!   Windows NT 4.0 kernel sources, re-implemented as safe, idiomatic Rust:
//!   NTSTATUS encoding and values, the PE loader validation order, the
//!   object manager handle encoding, the ordered process creation sequence
//!   and the registry hive cell model. Nothing is copied verbatim; every
//!   algorithm is re-expressed with Rust types and checked arithmetic.
//! - **Original methods (~50%)** are AyanamiOS inventions that do not exist
//!   in NT 4.0: Linux path translation with a mount table, a typed,
//!   table-driven syscall dispatch (instead of a naked service table), a
//!   transactional overlay on top of the registry model, and the hybrid
//!   execution planner that analyses a PE image and chooses between the
//!   native Rust loader path and a Wine backend, with sandbox integration.
//!
//! The crate stays free of `unsafe` and of third-party dependencies, like
//! the rest of the workspace.
//!
//! # Module map
//!
//! | Module | Kind | Purpose |
//! |---|---|---|
//! | [`status`] | port | NTSTATUS values and encoding |
//! | [`ntstring`] | port | counted Unicode strings (`UNICODE_STRING` concept) |
//! | [`pe`] | port | PE32/PE32+ header, sections, imports, exports, relocations |
//! | [`loader`] | port | image mapping, base relocations, import resolution |
//! | [`ob`] | port | object manager: handle table, directories, reference counts |
//! | [`ps`] | port | ordered process creation sequence |
//! | [`reg`] | port + original | hive/cell model, value queries, overlay, persistence |
//! | [`paths`] | original | NT path parsing and NT-to-Linux translation |
//! | [`syscall`] | original | typed service dispatch with argument probing |
//! | [`exec`] | original | hybrid execution planner (native loader vs Wine backend) |

pub mod exec;
pub mod loader;
pub mod ntstring;
pub mod ob;
pub mod paths;
pub mod pe;
pub mod ps;
pub mod reg;
pub mod status;
pub mod syscall;

use std::fmt;

/// Error type for the NT compatibility core.
///
/// Many operations fail with an [`status::NtStatus`]; that status is kept
/// inside the error so callers can map failures back to NT semantics.
#[derive(Debug)]
pub enum NtError {
    /// The operation failed with an NT status code.
    Status(status::NtStatus),
    /// The requested item does not exist.
    NotFound(String),
    /// A value failed validation.
    Invalid(String),
    /// A file system operation failed.
    Io(String),
}

impl fmt::Display for NtError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Status(status) => {
                write!(f, "NT status {:#010x} ({})", status.raw(), status.name())
            }
            Self::NotFound(name) => write!(f, "'{name}' was not found"),
            Self::Invalid(message) => write!(f, "invalid value: {message}"),
            Self::Io(message) => write!(f, "file system error: {message}"),
        }
    }
}

impl std::error::Error for NtError {}

impl From<status::NtStatus> for NtError {
    fn from(status: status::NtStatus) -> Self {
        Self::Status(status)
    }
}

pub(crate) fn invalid<T>(message: impl Into<String>) -> Result<T, NtError> {
    Err(NtError::Invalid(message.into()))
}
