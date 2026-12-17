//! Error type for the services crate.

use std::fmt;
use std::io;
use std::path::PathBuf;

use rustnt_config::ParseError;

/// Errors produced while loading, ordering or running services.
#[derive(Debug)]
pub enum ServiceError {
    /// The definition text is not valid configuration syntax.
    Parse(ParseError),
    /// A required key is missing.
    MissingKey {
        /// Section name.
        section: &'static str,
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
    /// Two definitions use the same name.
    DuplicateService(String),
    /// A `requires` entry names a service that does not exist.
    MissingDependency {
        /// The service with the dependency.
        service: String,
        /// The missing service.
        dependency: String,
    },
    /// Services depend on each other in a cycle; lists the services involved.
    DependencyCycle(Vec<String>),
    /// No service has this name.
    UnknownService(String),
    /// Reading a definition file or directory failed.
    Io {
        /// Path that failed.
        path: PathBuf,
        /// Underlying error.
        source: io::Error,
    },
    /// An error inside a specific definition file.
    File {
        /// The definition file.
        path: PathBuf,
        /// What was wrong with it.
        error: Box<ServiceError>,
    },
}

impl fmt::Display for ServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(error) => write!(f, "invalid service definition: {error}"),
            Self::MissingKey { section, key } => {
                write!(f, "service definition is missing '{section}.{key}'")
            }
            Self::InvalidValue { key, reason } => {
                write!(f, "service key '{key}' is invalid: {reason}")
            }
            Self::DuplicateService(name) => write!(f, "service '{name}' is defined more than once"),
            Self::MissingDependency {
                service,
                dependency,
            } => write!(
                f,
                "service '{service}' requires unknown service '{dependency}'"
            ),
            Self::DependencyCycle(names) => {
                write!(f, "services form a dependency cycle: {}", names.join(", "))
            }
            Self::UnknownService(name) => write!(f, "unknown service '{name}'"),
            Self::Io { path, source } => write!(f, "cannot read {}: {source}", path.display()),
            Self::File { path, error } => write!(f, "{}: {error}", path.display()),
        }
    }
}

impl std::error::Error for ServiceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Parse(error) => Some(error),
            Self::Io { source, .. } => Some(source),
            Self::File { error, .. } => Some(error.as_ref()),
            _ => None,
        }
    }
}

impl From<ParseError> for ServiceError {
    fn from(error: ParseError) -> Self {
        Self::Parse(error)
    }
}
