//! Package management core: versions, manifests, repository index,
//! dependency resolution and the installed-package database.
//!
//! Not implemented yet (planned for Phase 3 and Phase 6): the package archive
//! container, install/remove transactions that touch the filesystem, update
//! flow and signature verification. The native package extension is the
//! unresolved placeholder `{PACKAGE_EXTENSION}`; nothing here depends on it.

pub mod database;
pub mod dependency;
pub mod error;
pub mod index;
pub mod manifest;
pub mod resolver;
pub mod version;

pub use database::{InstalledDatabase, InstalledPackage};
pub use dependency::{validate_package_name, Dependency};
pub use error::PkgError;
pub use index::{Index, IndexEntry};
pub use manifest::Manifest;
pub use resolver::resolve;
pub use version::{Version, VersionReq};
