//! Repository index.
//!
//! One section per package version, named `name@version`:
//!
//! ```toml
//! [notes@1.2.0]
//! description = "A note-taking app"
//! architecture = "any"
//! checksum = "<64 lowercase hex characters, SHA-256 of the package file>"
//! size = 123456
//! depends = ["libsqlite >=3.40.0", "theme-core"]
//! ```

use std::collections::BTreeSet;

use rustnt_config::{self as config, Document, Value};
use rustnt_security::integrity::is_valid_sha256_hex;

use crate::dependency::{validate_package_name, Dependency};
use crate::error::PkgError;
use crate::manifest::{parse_architecture, Manifest};
use crate::version::Version;

/// One downloadable package version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexEntry {
    /// Package name.
    pub name: String,
    /// Package version.
    pub version: Version,
    /// One-line description.
    pub description: String,
    /// Target architecture, or `any`.
    pub architecture: String,
    /// Lowercase hex SHA-256 of the package file.
    pub checksum: String,
    /// Package file size in bytes.
    pub size: u64,
    /// Packages this version needs.
    pub depends: Vec<Dependency>,
}

impl IndexEntry {
    /// Builds an entry from a manifest and the measured package file.
    pub fn from_manifest(manifest: &Manifest, checksum: &str, size: u64) -> Result<Self, PkgError> {
        let checksum = checksum.trim().to_ascii_lowercase();
        if !is_valid_sha256_hex(&checksum) {
            return Err(PkgError::Security(
                rustnt_security::SecurityError::InvalidChecksum(checksum),
            ));
        }
        Ok(Self {
            name: manifest.name.clone(),
            version: manifest.version,
            description: manifest.description.clone(),
            architecture: manifest.architecture.clone(),
            checksum,
            size,
            depends: manifest.dependencies.clone(),
        })
    }

    /// The section name `name@version`.
    pub fn id(&self) -> String {
        format!("{}@{}", self.name, self.version)
    }
}

/// A set of package versions, sorted by name and then version.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Index {
    entries: Vec<IndexEntry>,
}

impl Index {
    /// Builds an index; rejects duplicate `name@version` pairs.
    pub fn from_entries(mut entries: Vec<IndexEntry>) -> Result<Self, PkgError> {
        entries.sort_by(|a, b| a.name.cmp(&b.name).then(a.version.cmp(&b.version)));
        for pair in entries.windows(2) {
            if pair[0].name == pair[1].name && pair[0].version == pair[1].version {
                return Err(PkgError::DuplicateEntry(pair[0].id()));
            }
        }
        Ok(Self { entries })
    }

    /// Parses index text.
    pub fn parse(text: &str) -> Result<Self, PkgError> {
        let document = config::parse(text)?;
        let mut entries = Vec::new();
        for (section, table) in document.sections() {
            if section.is_empty() {
                continue;
            }
            let invalid_section = || PkgError::InvalidValue {
                key: section.to_string(),
                reason: "section name must be 'name@version'".to_string(),
            };
            let (name, version_text) = section.split_once('@').ok_or_else(invalid_section)?;
            validate_package_name(name)?;
            let version: Version = version_text.parse()?;

            let checksum = string_key(&document, section, "checksum")?.to_ascii_lowercase();
            if !is_valid_sha256_hex(&checksum) {
                return Err(PkgError::InvalidValue {
                    key: format!("{section}.checksum"),
                    reason: "must be 64 hexadecimal characters".to_string(),
                });
            }
            let size = match table.get("size") {
                Some(Value::Integer(number)) => {
                    u64::try_from(*number).map_err(|_| PkgError::InvalidValue {
                        key: format!("{section}.size"),
                        reason: "must not be negative".to_string(),
                    })?
                }
                _ => {
                    return Err(PkgError::MissingKey {
                        section: section.to_string(),
                        key: "size",
                    })
                }
            };
            let depends = match table.get("depends") {
                None => Vec::new(),
                Some(Value::Array(items)) => items
                    .iter()
                    .map(|item| {
                        item.as_str()
                            .ok_or_else(|| PkgError::InvalidValue {
                                key: format!("{section}.depends"),
                                reason: "must be an array of strings".to_string(),
                            })?
                            .parse()
                    })
                    .collect::<Result<Vec<Dependency>, _>>()?,
                Some(_) => {
                    return Err(PkgError::InvalidValue {
                        key: format!("{section}.depends"),
                        reason: "must be an array of strings".to_string(),
                    })
                }
            };

            entries.push(IndexEntry {
                name: name.to_string(),
                version,
                description: document
                    .get_str(section, "description")
                    .unwrap_or("")
                    .to_string(),
                architecture: parse_architecture(document.get_str(section, "architecture"))?,
                checksum,
                size,
                depends,
            });
        }
        Self::from_entries(entries)
    }

    /// Renders text that [`Index::parse`] reads back identically.
    pub fn render(&self) -> String {
        let mut document = Document::new();
        for entry in &self.entries {
            let section = entry.id();
            document.set(
                &section,
                "description",
                Value::String(entry.description.clone()),
            );
            document.set(
                &section,
                "architecture",
                Value::String(entry.architecture.clone()),
            );
            document.set(&section, "checksum", Value::String(entry.checksum.clone()));
            // Sizes beyond i64::MAX cannot occur for real files.
            document.set(
                &section,
                "size",
                Value::Integer(i64::try_from(entry.size).unwrap_or(i64::MAX)),
            );
            if !entry.depends.is_empty() {
                document.set(
                    &section,
                    "depends",
                    Value::Array(
                        entry
                            .depends
                            .iter()
                            .map(|dependency| Value::String(dependency.to_string()))
                            .collect(),
                    ),
                );
            }
        }
        document.render()
    }

    /// All entries, sorted by name and version.
    pub fn entries(&self) -> &[IndexEntry] {
        &self.entries
    }

    /// Returns true if the index has no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// All versions of a package, newest first.
    pub fn versions(&self, name: &str) -> Vec<&IndexEntry> {
        let mut found: Vec<&IndexEntry> = self
            .entries
            .iter()
            .filter(|entry| entry.name == name)
            .collect();
        found.sort_by_key(|entry| std::cmp::Reverse(entry.version));
        found
    }

    /// One exact version.
    pub fn get(&self, name: &str, version: &Version) -> Option<&IndexEntry> {
        self.entries
            .iter()
            .find(|entry| entry.name == name && entry.version == *version)
    }

    /// Returns true if any version of the package exists.
    pub fn has_package(&self, name: &str) -> bool {
        self.entries.iter().any(|entry| entry.name == name)
    }

    /// The newest version of each package whose name or description contains
    /// the query (case-insensitive), sorted by name.
    pub fn search(&self, query: &str) -> Vec<&IndexEntry> {
        let query = query.trim().to_lowercase();
        let mut seen = BTreeSet::new();
        let mut results = Vec::new();
        for entry in &self.entries {
            let matches = entry.name.to_lowercase().contains(&query)
                || entry.description.to_lowercase().contains(&query);
            if matches && seen.insert(entry.name.as_str()) {
                if let Some(latest) = self.versions(&entry.name).first() {
                    results.push(*latest);
                }
            }
        }
        results
    }
}

fn string_key(document: &Document, section: &str, key: &'static str) -> Result<String, PkgError> {
    document
        .get_str(section, key)
        .map(str::to_string)
        .ok_or_else(|| PkgError::MissingKey {
            section: section.to_string(),
            key,
        })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const CHECKSUM: &str =
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    pub(crate) fn entry(name: &str, version: &str, depends: &[&str]) -> IndexEntry {
        IndexEntry {
            name: name.to_string(),
            version: version.parse().expect("valid version"),
            description: format!("{name} package"),
            architecture: "any".to_string(),
            checksum: CHECKSUM.to_string(),
            size: 100,
            depends: depends
                .iter()
                .map(|d| d.parse().expect("valid dependency"))
                .collect(),
        }
    }

    const SAMPLE: &str = r#"
[notes@1.0.0]
description = "Notes app"
checksum = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
size = 2048
depends = ["libsqlite >=3.40.0", "theme-core"]

[notes@1.1.0]
checksum = "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD"
size = 4096

[libsqlite@3.45.0]
description = "Embedded database"
architecture = "x86_64"
checksum = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
size = 1
"#;

    #[test]
    fn parses_an_index() {
        let index = Index::parse(SAMPLE).expect("parses");
        assert_eq!(index.entries().len(), 3);
        let notes = index.versions("notes");
        assert_eq!(notes[0].version, Version::new(1, 1, 0));
        assert_eq!(
            notes[0].checksum, CHECKSUM,
            "checksums are normalized to lowercase"
        );
        assert_eq!(notes[1].depends.len(), 2);
        assert_eq!(
            index
                .get("libsqlite", &Version::new(3, 45, 0))
                .map(|e| e.size),
            Some(1)
        );
        assert!(index.has_package("notes"));
        assert!(!index.has_package("ghost"));
    }

    #[test]
    fn render_round_trips() {
        let index = Index::parse(SAMPLE).expect("parses");
        let rendered = index.render();
        assert_eq!(Index::parse(&rendered).expect("reparses"), index);
    }

    #[test]
    fn searches_by_name_and_description() {
        let index = Index::parse(SAMPLE).expect("parses");
        let by_name = index.search("NOTE");
        assert_eq!(by_name.len(), 1);
        assert_eq!(
            by_name[0].version,
            Version::new(1, 1, 0),
            "newest version is reported"
        );
        assert_eq!(index.search("embedded").len(), 1);
        assert!(index.search("zzz").is_empty());
    }

    #[test]
    fn rejects_invalid_entries() {
        let bad_checksum = "[a@1.0.0]\nchecksum = \"abc\"\nsize = 1\n";
        assert!(matches!(
            Index::parse(bad_checksum),
            Err(PkgError::InvalidValue { .. })
        ));
        let missing_size = format!("[a@1.0.0]\nchecksum = \"{CHECKSUM}\"\n");
        assert!(matches!(
            Index::parse(&missing_size),
            Err(PkgError::MissingKey { key: "size", .. })
        ));
        let negative = format!("[a@1.0.0]\nchecksum = \"{CHECKSUM}\"\nsize = -1\n");
        assert!(matches!(
            Index::parse(&negative),
            Err(PkgError::InvalidValue { .. })
        ));
        let no_version = format!("[a]\nchecksum = \"{CHECKSUM}\"\nsize = 1\n");
        assert!(matches!(
            Index::parse(&no_version),
            Err(PkgError::InvalidValue { .. })
        ));
        let bad_depends =
            format!("[a@1.0.0]\nchecksum = \"{CHECKSUM}\"\nsize = 1\ndepends = [1]\n");
        assert!(matches!(
            Index::parse(&bad_depends),
            Err(PkgError::InvalidValue { .. })
        ));
    }

    #[test]
    fn rejects_duplicate_entries() {
        let result = Index::from_entries(vec![entry("a", "1.0.0", &[]), entry("a", "1.0.0", &[])]);
        assert!(matches!(result, Err(PkgError::DuplicateEntry(id)) if id == "a@1.0.0"));
    }

    #[test]
    fn builds_entries_from_manifests() {
        let manifest = Manifest::parse(
            "[package]\nname = \"app\"\nversion = \"2.0.0\"\n[dependencies]\nlib = \"^1.0.0\"\n",
        )
        .expect("manifest parses");
        let entry =
            IndexEntry::from_manifest(&manifest, &CHECKSUM.to_uppercase(), 10).expect("builds");
        assert_eq!(entry.id(), "app@2.0.0");
        assert_eq!(entry.checksum, CHECKSUM);
        assert_eq!(entry.depends.len(), 1);
        assert!(IndexEntry::from_manifest(&manifest, "short", 10).is_err());
    }
}
