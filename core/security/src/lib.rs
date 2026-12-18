//! Security primitives: checksums, application permissions, sandbox profiles,
//! password hashing and user accounts.
//!
//! Signature verification is not implemented yet (it needs an audited
//! external crate and is planned for Phase 6). Checksums protect against
//! corruption and, when the index itself is trusted, against tampering of
//! individual packages.

pub mod accounts;
pub mod error;
pub mod integrity;
pub mod password;
pub mod permissions;
pub mod sandbox;
pub mod sha256;

pub use accounts::{AccountError, AccountStore, UserAccount};
pub use error::SecurityError;
pub use password::PasswordHash;
pub use permissions::{AppPermissions, Capability, PermissionSet};
pub use sandbox::{AccessMode, PathRule, SandboxProfile};
