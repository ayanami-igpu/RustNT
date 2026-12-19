//! Security primitives: checksums, Ed25519 signature verification and trusted
//! keyrings, application permissions, sandbox profiles, password hashing and
//! user accounts, firewall rules and crash reports.
//!
//! Signature verification is implemented here without external crates and is
//! checked against the RFC 8032 test vectors. It has not had an independent
//! audit; treat it as a reviewed implementation, not an audited library.
//! Only verification exists (no signing or secret-key handling).

pub mod accounts;
pub mod crash;
pub mod ed25519;
pub mod error;
pub mod firewall;
pub mod integrity;
pub mod keyring;
pub mod password;
pub mod permissions;
pub mod sandbox;
pub mod sha256;
pub mod sha512;

pub use accounts::{AccountError, AccountStore, UserAccount};
pub use error::SecurityError;
pub use keyring::{Keyring, SignatureError};
pub use password::PasswordHash;
pub use permissions::{AppPermissions, Capability, PermissionSet};
pub use sandbox::{AccessMode, PathRule, SandboxProfile};
