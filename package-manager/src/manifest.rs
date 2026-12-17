//! Package manifest.
//!
//! ```toml
//! [package]
//! name = "notes"
//! version = "1.2.0"
//! description = "A note-taking app"
//! architecture = "x86_64"      # optional, default "any"
//!
//! [dependencies]
//! libsqlite = ">=3.40.0"
//!
//! [permissions]
//! requested = ["network", "notifications"]
//! ```

use rustnt_config::{self as config, Document, Value};
use rustnt_security::PermissionSet;

use crate::dependency::{validate_package_name, Dependency};
use crate::error::PkgError;
use crate::version::{Version, VersionReq};

/// A parsed package manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// Package name.
    pub name: String,
    /// Package version.
    pub version: Version,
    /// One-line description.
    pub description: String,
    /// Target architecture, or `any`.
    pub architecture: String,
    /// Packages this package needs.
    pub dependencies: Vec<Dependency>,
    /// Permissions the application asks for.
    pub permissions: PermissionSet,
}

impl Manifest {
    /// Parses manifest text.
    pub fn parse(text: &str) -> Result<Self, PkgError> {
        let document = config::parse(text)?;

        let name = required_str(&document, "package", "name")?;
        validate_package_name(&name)?;
        let version = required_str(&document, "package", "version")?.parse()?;
        let architecture = parse_architecture(document.get_str("package", "architecture"))?;

        let mut dependencies = Vec::new();
        if let Some(table) = document.section("dependencies") {
            for (dependency_name, value) in table {
                let requirement: VersionReq = value
                    .as_str()
                    .ok_or_else(|| PkgError::InvalidValue {
                        key: dependency_name.clone(),
                        reason: "dependency requirement must be a string".to_string(),
                    })?
                    .parse()?;
                dependencies.push(Dependency::new(dependency_name, requirement)?);
            }
        }

        let permissions = match document.get("permissions", "requested") {
            None => PermissionSet::new(),
            Some(Value::Array(items)) => {
                let names: Option<Vec<&str>> = items.iter().map(Value::as_str).collect();
                let names = names.ok_or_else(|| PkgError::InvalidValue {
                    key: "permissions.requested".to_string(),
                    reason: "must be an array of strings".to_string(),
                })?;
                PermissionSet::parse_list(names)?
            }
            Some(_) => {
                return Err(PkgError::InvalidValue {
                    key: "permissions.requested".to_string(),
                    reason: "must be an array of strings".to_string(),
                })
            }
        };

        Ok(Self {
            name,
            version,
            description: document
                .get_str("package", "description")
                .unwrap_or("")
                .to_string(),
            architecture,
            dependencies,
            permissions,
        })
    }
}

pub(crate) fn parse_architecture(value: Option<&str>) -> Result<String, PkgError> {
    let architecture = value.unwrap_or("any");
    let valid = !architecture.is_empty()
        && architecture.len() <= 16
        && architecture
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_');
    if valid {
        Ok(architecture.to_string())
    } else {
        Err(PkgError::InvalidValue {
            key: "architecture".to_string(),
            reason: format!("'{architecture}' must be 1-16 lowercase letters, digits or '_'"),
        })
    }
}

fn required_str(document: &Document, section: &str, key: &'static str) -> Result<String, PkgError> {
    match document.get_str(section, key) {
        Some(value) if !value.trim().is_empty() => Ok(value.to_string()),
        _ => Err(PkgError::MissingKey {
            section: section.to_string(),
            key,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_security::Capability;

    const FULL: &str = r#"
[package]
name = "notes"
version = "1.2.0"
description = "A note-taking app"
architecture = "x86_64"

[dependencies]
libsqlite = ">=3.40.0"
theme-core = "*"

[permissions]
requested = ["network", "notifications"]
"#;

    #[test]
    fn parses_a_full_manifest() {
        let manifest = Manifest::parse(FULL).expect("parses");
        assert_eq!(manifest.name, "notes");
        assert_eq!(manifest.version, Version::new(1, 2, 0));
        assert_eq!(manifest.description, "A note-taking app");
        assert_eq!(manifest.architecture, "x86_64");
        let names: Vec<&str> = manifest
            .dependencies
            .iter()
            .map(|d| d.name.as_str())
            .collect();
        assert_eq!(names, vec!["libsqlite", "theme-core"]);
        assert!(manifest.permissions.contains(Capability::Network));
        assert!(manifest.permissions.contains(Capability::Notifications));
        assert!(!manifest.permissions.contains(Capability::Camera));
    }

    #[test]
    fn applies_defaults() {
        let manifest =
            Manifest::parse("[package]\nname = \"tiny\"\nversion = \"0.1.0\"\n").expect("parses");
        assert_eq!(manifest.architecture, "any");
        assert!(manifest.dependencies.is_empty());
        assert!(manifest.permissions.is_empty());
        assert_eq!(manifest.description, "");
    }

    #[test]
    fn rejects_invalid_manifests() {
        assert!(matches!(
            Manifest::parse("[package]\nname = \"x\"\n"),
            Err(PkgError::MissingKey { key: "version", .. })
        ));
        assert!(matches!(
            Manifest::parse("[package]\nname = \"Bad Name\"\nversion = \"1.0.0\"\n"),
            Err(PkgError::InvalidName(_))
        ));
        assert!(matches!(
            Manifest::parse("[package]\nname = \"x\"\nversion = \"1.0\"\n"),
            Err(PkgError::InvalidVersion(_))
        ));
        assert!(matches!(
            Manifest::parse("[package]\nname = \"x\"\nversion = \"1.0.0\"\n[permissions]\nrequested = [\"teleport\"]\n"),
            Err(PkgError::Security(_))
        ));
        assert!(matches!(
            Manifest::parse(
                "[package]\nname = \"x\"\nversion = \"1.0.0\"\n[dependencies]\nlib = 3\n"
            ),
            Err(PkgError::InvalidValue { .. })
        ));
        assert!(matches!(
            Manifest::parse(
                "[package]\nname = \"x\"\nversion = \"1.0.0\"\narchitecture = \"X86\"\n"
            ),
            Err(PkgError::InvalidValue { .. })
        ));
        assert!(matches!(
            Manifest::parse("garbage"),
            Err(PkgError::Config(_))
        ));
    }
}
