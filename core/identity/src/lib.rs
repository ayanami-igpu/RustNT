//! OS identity loaded from `identity.toml`.
//!
//! Values written as `{UPPER_SNAKE_CASE}` are placeholders. They are never
//! replaced automatically; code that needs a value must call an accessor that
//! fails while the value is still a placeholder.

use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use rustnt_config::{self as config, Document};

/// The identity file embedded at compile time.
pub const EMBEDDED_IDENTITY: &str = include_str!("../../../identity.toml");

/// Errors produced while loading or using the identity.
#[derive(Debug)]
pub enum IdentityError {
    /// The identity file could not be read.
    Io(io::Error),
    /// The identity file is not valid configuration syntax.
    Parse(config::ParseError),
    /// A required key is missing or empty.
    MissingKey {
        /// Section name.
        section: &'static str,
        /// Key name.
        key: &'static str,
    },
    /// A value is still a placeholder but a concrete value is required.
    UnresolvedPlaceholder {
        /// Dotted key, for example `package.extension`.
        key: &'static str,
        /// The placeholder text.
        placeholder: String,
    },
    /// A value is present but not acceptable.
    InvalidValue {
        /// Dotted key.
        key: &'static str,
        /// Why the value was rejected.
        reason: &'static str,
    },
}

impl fmt::Display for IdentityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "cannot read identity file: {error}"),
            Self::Parse(error) => write!(f, "invalid identity file: {error}"),
            Self::MissingKey { section, key } => {
                write!(f, "identity key '{section}.{key}' is missing or empty")
            }
            Self::UnresolvedPlaceholder { key, placeholder } => write!(
                f,
                "identity key '{key}' is still the placeholder {placeholder}; \
                 set a real value in identity.toml first"
            ),
            Self::InvalidValue { key, reason } => {
                write!(f, "identity key '{key}' is invalid: {reason}")
            }
        }
    }
}

impl std::error::Error for IdentityError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Parse(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for IdentityError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<config::ParseError> for IdentityError {
    fn from(error: config::ParseError) -> Self {
        Self::Parse(error)
    }
}

/// The identity of the operating system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// Display name of the OS.
    pub name: String,
    /// Project codename.
    pub codename: String,
    /// Developer URL.
    pub developer_url: String,
    /// OS version string (not the Cargo crate version).
    pub version: String,
    /// Raw package extension; may be a placeholder. Use [`Identity::package_extension`].
    pub package_extension: String,
    /// Raw project root name; may be a placeholder.
    pub project_root: String,
}

impl Identity {
    /// Loads the identity embedded at compile time.
    pub fn embedded() -> Result<Self, IdentityError> {
        Self::parse(EMBEDDED_IDENTITY)
    }

    /// Loads an identity file from disk.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, IdentityError> {
        let text = fs::read_to_string(path)?;
        Self::parse(&text)
    }

    /// Parses identity text.
    pub fn parse(text: &str) -> Result<Self, IdentityError> {
        let document = config::parse(text)?;
        Ok(Self {
            name: required(&document, "os", "name")?,
            codename: required(&document, "os", "codename")?,
            developer_url: required(&document, "os", "developer_url")?,
            version: required(&document, "os", "version")?,
            package_extension: required(&document, "package", "extension")?,
            project_root: required(&document, "project", "root")?,
        })
    }

    /// Returns the package extension, failing while it is a placeholder.
    pub fn package_extension(&self) -> Result<&str, IdentityError> {
        let value = self.package_extension.as_str();
        if is_placeholder(value) {
            return Err(IdentityError::UnresolvedPlaceholder {
                key: "package.extension",
                placeholder: value.to_string(),
            });
        }
        let valid = !value.is_empty()
            && value.len() <= 16
            && value
                .chars()
                .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit());
        if !valid {
            return Err(IdentityError::InvalidValue {
                key: "package.extension",
                reason: "must be 1-16 lowercase ASCII letters or digits, without a leading dot",
            });
        }
        Ok(value)
    }

    /// Lists the dotted keys that are still placeholders.
    pub fn unresolved_placeholders(&self) -> Vec<&'static str> {
        let fields: [(&'static str, &str); 6] = [
            ("os.name", &self.name),
            ("os.codename", &self.codename),
            ("os.developer_url", &self.developer_url),
            ("os.version", &self.version),
            ("package.extension", &self.package_extension),
            ("project.root", &self.project_root),
        ];
        fields
            .into_iter()
            .filter(|(_, value)| is_placeholder(value))
            .map(|(key, _)| key)
            .collect()
    }
}

/// Returns true for values of the form `{UPPER_SNAKE_CASE}`.
pub fn is_placeholder(value: &str) -> bool {
    let trimmed = value.trim();
    trimmed.len() > 2
        && trimmed.starts_with('{')
        && trimmed.ends_with('}')
        && trimmed[1..trimmed.len() - 1]
            .chars()
            .all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '_')
}

fn required(
    document: &Document,
    section: &'static str,
    key: &'static str,
) -> Result<String, IdentityError> {
    match document.get_str(section, key) {
        Some(value) if !value.trim().is_empty() => Ok(value.to_string()),
        _ => Err(IdentityError::MissingKey { section, key }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_with_extension(extension: &str) -> String {
        format!(
            "[os]\nname = \"Test OS\"\ncodename = \"T\"\ndeveloper_url = \"https://example.invalid\"\n\
             version = \"0.0\"\n[package]\nextension = \"{extension}\"\n[project]\nroot = \"{{PROJECT_ROOT}}\"\n"
        )
    }

    #[test]
    fn embedded_identity_matches_the_given_identity() {
        let identity = Identity::embedded().expect("embedded identity parses");
        assert_eq!(identity.name, "AyanamiOS (RustNT)");
        assert_eq!(identity.codename, "RustNT");
        assert_eq!(identity.developer_url, "https://github.com/ayanami-igpu");
        assert_eq!(identity.version, "0.0");
    }

    #[test]
    fn placeholders_are_never_resolved_automatically() {
        let identity = Identity::embedded().expect("embedded identity parses");
        assert!(matches!(
            identity.package_extension(),
            Err(IdentityError::UnresolvedPlaceholder {
                key: "package.extension",
                ..
            })
        ));
        assert!(identity
            .unresolved_placeholders()
            .contains(&"package.extension"));
        assert!(identity.unresolved_placeholders().contains(&"project.root"));
        assert!(!identity.unresolved_placeholders().contains(&"os.name"));
    }

    #[test]
    fn accepts_a_resolved_extension() {
        let identity = Identity::parse(&text_with_extension("tst1")).expect("parses");
        assert_eq!(identity.package_extension().expect("valid"), "tst1");
    }

    #[test]
    fn rejects_invalid_extensions() {
        for bad in [
            "a.b",
            ".pkg",
            "UPPER",
            "with space",
            "",
            "waytoolongextension123",
        ] {
            let identity = Identity::parse(&text_with_extension(bad));
            match identity {
                Ok(identity) => assert!(
                    identity.package_extension().is_err(),
                    "extension '{bad}' should be rejected"
                ),
                Err(IdentityError::MissingKey { .. }) => {}
                Err(other) => panic!("unexpected error for '{bad}': {other}"),
            }
        }
    }

    #[test]
    fn reports_missing_keys() {
        let error = Identity::parse("[os]\nname = \"x\"\n").expect_err("missing keys");
        assert!(matches!(
            error,
            IdentityError::MissingKey {
                section: "os",
                key: "codename"
            }
        ));
    }

    #[test]
    fn placeholder_detection() {
        assert!(is_placeholder("{PACKAGE_EXTENSION}"));
        assert!(is_placeholder("{A1}"));
        assert!(!is_placeholder("{}"));
        assert!(!is_placeholder("{lower}"));
        assert!(!is_placeholder("plain"));
    }
}
