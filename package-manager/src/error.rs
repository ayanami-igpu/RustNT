//! Error type for the package manager.

use std::fmt;
use std::io;
use std::path::PathBuf;

use rustnt_config::ParseError;
use rustnt_security::SecurityError;

use crate::version::Version;

/// Errors produced by package management operations.
#[derive(Debug)]
pub enum PkgError {
    /// A version string is not `MAJOR.MINOR.PATCH`.
    InvalidVersion(String),
    /// A version requirement could not be parsed.
    InvalidRequirement(String),
    /// A package name is not acceptable.
    InvalidName(String),
    /// A dependency string could not be parsed.
    InvalidDependency(String),
    /// The text is not valid configuration syntax.
    Config(ParseError),
    /// A required key is missing.
    MissingKey {
        /// Section name.
        section: String,
        /// Key name.
        key: &'static str,
    },
    /// A key has an unacceptable value.
    InvalidValue {
        /// Key name.
        key: String,
        /// Why the value was rejected.
        reason: String,
    },
    /// The same `name@version` appears twice in an index.
    DuplicateEntry(String),
    /// A permission or checksum check failed.
    Security(SecurityError),
    /// No package of this name exists in the index.
    UnknownPackage(String),
    /// The package exists but no version satisfies the requirement.
    NoMatchingVersion {
        /// Package name.
        name: String,
        /// The requirement that could not be met.
        requirement: String,
    },
    /// Two requirements need different versions of the same package.
    Conflict {
        /// Package name.
        name: String,
        /// The version already selected.
        selected: Version,
        /// The requirement it does not satisfy.
        requirement: String,
    },
    /// The resolver gave up after too many attempts.
    ResolutionTooComplex,
    /// A filesystem operation failed.
    Io {
        /// Path involved.
        path: PathBuf,
        /// Underlying error.
        source: io::Error,
    },
    /// The package is already installed.
    AlreadyInstalled(String),
    /// The package is not installed.
    NotInstalled(String),
    /// Other installed packages depend on the package.
    RequiredBy {
        /// The package that was to be removed.
        package: String,
        /// Installed packages that depend on it.
        dependents: Vec<String>,
    },
}

impl fmt::Display for PkgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidVersion(text) => {
                write!(f, "invalid version '{text}': expected MAJOR.MINOR.PATCH")
            }
            Self::InvalidRequirement(text) => write!(f, "invalid version requirement '{text}'"),
            Self::InvalidName(name) => write!(
                f,
                "invalid package name '{name}': use 1-64 lowercase letters, digits, '-' or '_', \
                 not starting with '-'"
            ),
            Self::InvalidDependency(text) => write!(f, "invalid dependency '{text}'"),
            Self::Config(error) => write!(f, "{error}"),
            Self::MissingKey { section, key } => write!(f, "missing key '{key}' in [{section}]"),
            Self::InvalidValue { key, reason } => write!(f, "invalid value for '{key}': {reason}"),
            Self::DuplicateEntry(entry) => write!(f, "duplicate index entry '{entry}'"),
            Self::Security(error) => write!(f, "{error}"),
            Self::UnknownPackage(name) => write!(f, "package '{name}' was not found"),
            Self::NoMatchingVersion { name, requirement } => {
                write!(f, "no version of '{name}' satisfies '{requirement}'")
            }
            Self::Conflict {
                name,
                selected,
                requirement,
            } => write!(
                f,
                "conflict on '{name}': version {selected} was selected but '{requirement}' is required"
            ),
            Self::ResolutionTooComplex => {
                write!(f, "dependency resolution exceeded its attempt limit")
            }
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::AlreadyInstalled(name) => write!(f, "package '{name}' is already installed"),
            Self::NotInstalled(name) => write!(f, "package '{name}' is not installed"),
            Self::RequiredBy {
                package,
                dependents,
            } => write!(
                f,
                "cannot remove '{package}': required by {}",
                dependents.join(", ")
            ),
        }
    }
}

impl std::error::Error for PkgError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Config(error) => Some(error),
            Self::Security(error) => Some(error),
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl From<ParseError> for PkgError {
    fn from(error: ParseError) -> Self {
        Self::Config(error)
    }
}

impl From<SecurityError> for PkgError {
    fn from(error: SecurityError) -> Self {
        Self::Security(error)
    }
}
