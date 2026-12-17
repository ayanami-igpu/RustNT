//! Installed-package database.
//!
//! One record file per package (`<name>.toml`) in a directory. Records are
//! written to a temporary file and renamed, so a crash never leaves a
//! half-written record. The API is deliberately small so the storage backend
//! can move to SQLite later.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rustnt_config::{self as config, Document, Value};

use crate::dependency::{validate_package_name, Dependency};
use crate::error::PkgError;
use crate::version::Version;

/// What the database remembers about an installed package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledPackage {
    /// Package name.
    pub name: String,
    /// Installed version.
    pub version: Version,
    /// Dependencies recorded at install time.
    pub depends: Vec<Dependency>,
    /// Files installed by this package, as paths.
    pub files: Vec<String>,
}

impl InstalledPackage {
    fn render(&self) -> String {
        let mut document = Document::new();
        document.set("package", "name", Value::String(self.name.clone()));
        document.set(
            "package",
            "version",
            Value::String(self.version.to_string()),
        );
        document.set(
            "package",
            "depends",
            Value::Array(
                self.depends
                    .iter()
                    .map(|dependency| Value::String(dependency.to_string()))
                    .collect(),
            ),
        );
        document.set(
            "package",
            "files",
            Value::Array(self.files.iter().cloned().map(Value::String).collect()),
        );
        document.render()
    }

    fn parse(text: &str) -> Result<Self, PkgError> {
        let document = config::parse(text)?;
        let missing = |key: &'static str| PkgError::MissingKey {
            section: "package".to_string(),
            key,
        };
        let name = document
            .get_str("package", "name")
            .ok_or_else(|| missing("name"))?;
        validate_package_name(name)?;
        let version = document
            .get_str("package", "version")
            .ok_or_else(|| missing("version"))?
            .parse()?;
        let depends = string_array(&document, "depends")?
            .iter()
            .map(|text| text.parse())
            .collect::<Result<Vec<Dependency>, _>>()?;
        Ok(Self {
            name: name.to_string(),
            version,
            depends,
            files: string_array(&document, "files")?,
        })
    }
}

fn string_array(document: &Document, key: &str) -> Result<Vec<String>, PkgError> {
    match document.get("package", key) {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| {
                item.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| PkgError::InvalidValue {
                        key: key.to_string(),
                        reason: "must be an array of strings".to_string(),
                    })
            })
            .collect(),
        Some(_) => Err(PkgError::InvalidValue {
            key: key.to_string(),
            reason: "must be an array of strings".to_string(),
        }),
    }
}

/// A directory of installed-package records.
#[derive(Debug, Clone)]
pub struct InstalledDatabase {
    dir: PathBuf,
}

impl InstalledDatabase {
    /// Opens the database, creating the directory when needed.
    pub fn open(dir: impl AsRef<Path>) -> Result<Self, PkgError> {
        let dir = dir.as_ref().to_path_buf();
        fs::create_dir_all(&dir).map_err(|source| io_error(&dir, source))?;
        Ok(Self { dir })
    }

    fn record_path(&self, name: &str) -> Result<PathBuf, PkgError> {
        validate_package_name(name)?;
        Ok(self.dir.join(format!("{name}.toml")))
    }

    /// Returns one package, or `None` when it is not installed.
    pub fn get(&self, name: &str) -> Result<Option<InstalledPackage>, PkgError> {
        let path = self.record_path(name)?;
        match fs::read_to_string(&path) {
            Ok(text) => InstalledPackage::parse(&text).map(Some),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(io_error(&path, source)),
        }
    }

    /// Lists all installed packages sorted by name.
    pub fn list(&self) -> Result<Vec<InstalledPackage>, PkgError> {
        let entries = fs::read_dir(&self.dir).map_err(|source| io_error(&self.dir, source))?;
        let mut packages = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|extension| extension != "toml") {
                continue;
            }
            let text = fs::read_to_string(&path).map_err(|source| io_error(&path, source))?;
            packages.push(InstalledPackage::parse(&text)?);
        }
        packages.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(packages)
    }

    /// Installed versions by package name, for the resolver.
    pub fn versions(&self) -> Result<BTreeMap<String, Version>, PkgError> {
        Ok(self
            .list()?
            .into_iter()
            .map(|package| (package.name, package.version))
            .collect())
    }

    /// Records a new package; fails if it is already installed.
    pub fn install(&self, package: &InstalledPackage) -> Result<(), PkgError> {
        if self.get(&package.name)?.is_some() {
            return Err(PkgError::AlreadyInstalled(package.name.clone()));
        }
        self.write(package)
    }

    /// Replaces the record of an installed package; fails if it is not installed.
    pub fn upgrade(&self, package: &InstalledPackage) -> Result<(), PkgError> {
        if self.get(&package.name)?.is_none() {
            return Err(PkgError::NotInstalled(package.name.clone()));
        }
        self.write(package)
    }

    /// Names of installed packages (other than `name`) that depend on `name`.
    pub fn dependents(&self, name: &str) -> Result<Vec<String>, PkgError> {
        Ok(self
            .list()?
            .into_iter()
            .filter(|package| {
                package.name != name
                    && package
                        .depends
                        .iter()
                        .any(|dependency| dependency.name == name)
            })
            .map(|package| package.name)
            .collect())
    }

    /// Removes a record and returns it so the caller can delete its files.
    /// Refuses while other installed packages depend on it.
    pub fn remove(&self, name: &str) -> Result<InstalledPackage, PkgError> {
        let path = self.record_path(name)?;
        let package = self
            .get(name)?
            .ok_or_else(|| PkgError::NotInstalled(name.to_string()))?;
        let dependents = self.dependents(name)?;
        if !dependents.is_empty() {
            return Err(PkgError::RequiredBy {
                package: name.to_string(),
                dependents,
            });
        }
        fs::remove_file(&path).map_err(|source| io_error(&path, source))?;
        Ok(package)
    }

    fn write(&self, package: &InstalledPackage) -> Result<(), PkgError> {
        let path = self.record_path(&package.name)?;
        let temporary = self.dir.join(format!("{}.toml.tmp", package.name));
        fs::write(&temporary, package.render()).map_err(|source| io_error(&temporary, source))?;
        fs::rename(&temporary, &path).map_err(|source| io_error(&path, source))
    }
}

fn io_error(path: &Path, source: io::Error) -> PkgError {
    PkgError::Io {
        path: path.to_path_buf(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_testutil::TempDir;

    fn package(name: &str, version: &str, depends: &[&str]) -> InstalledPackage {
        InstalledPackage {
            name: name.to_string(),
            version: version.parse().expect("valid version"),
            depends: depends
                .iter()
                .map(|d| d.parse().expect("valid dependency"))
                .collect(),
            files: vec![
                format!("/usr/bin/{name}"),
                "/usr/share/with \"quotes\"".to_string(),
            ],
        }
    }

    fn open() -> (TempDir, InstalledDatabase) {
        let dir = TempDir::new("rustnt-pkgdb").expect("temp dir");
        let database = InstalledDatabase::open(dir.path().join("db")).expect("open");
        (dir, database)
    }

    #[test]
    fn installs_and_reads_back() {
        let (_dir, database) = open();
        let notes = package("notes", "1.0.0", &["lib >=1.0.0"]);
        database.install(&notes).expect("install");
        assert_eq!(database.get("notes").expect("get"), Some(notes.clone()));
        assert_eq!(database.get("ghost").expect("get"), None);
        assert!(matches!(
            database.install(&notes),
            Err(PkgError::AlreadyInstalled(_))
        ));
    }

    #[test]
    fn lists_and_reports_versions() {
        let (_dir, database) = open();
        database
            .install(&package("b", "2.0.0", &[]))
            .expect("install b");
        database
            .install(&package("a", "1.0.0", &[]))
            .expect("install a");
        let names: Vec<String> = database
            .list()
            .expect("list")
            .into_iter()
            .map(|p| p.name)
            .collect();
        assert_eq!(names, vec!["a", "b"]);
        let versions = database.versions().expect("versions");
        assert_eq!(versions.get("b"), Some(&Version::new(2, 0, 0)));
    }

    #[test]
    fn upgrades_require_an_existing_record() {
        let (_dir, database) = open();
        assert!(matches!(
            database.upgrade(&package("a", "1.0.0", &[])),
            Err(PkgError::NotInstalled(_))
        ));
        database
            .install(&package("a", "1.0.0", &[]))
            .expect("install");
        database
            .upgrade(&package("a", "1.1.0", &[]))
            .expect("upgrade");
        assert_eq!(
            database.get("a").expect("get").map(|p| p.version),
            Some(Version::new(1, 1, 0))
        );
    }

    #[test]
    fn removal_is_refused_while_dependents_exist() {
        let (_dir, database) = open();
        database
            .install(&package("lib", "1.0.0", &[]))
            .expect("install lib");
        database
            .install(&package("app", "1.0.0", &["lib"]))
            .expect("install app");

        assert_eq!(database.dependents("lib").expect("dependents"), vec!["app"]);
        match database.remove("lib") {
            Err(PkgError::RequiredBy { dependents, .. }) => assert_eq!(dependents, vec!["app"]),
            other => panic!("expected RequiredBy, got {other:?}"),
        }

        let removed = database.remove("app").expect("remove app");
        assert_eq!(removed.name, "app");
        database
            .remove("lib")
            .expect("remove lib after app is gone");
        assert!(matches!(
            database.remove("lib"),
            Err(PkgError::NotInstalled(_))
        ));
    }

    #[test]
    fn rejects_path_traversal_names() {
        let (_dir, database) = open();
        assert!(matches!(
            database.get("../evil"),
            Err(PkgError::InvalidName(_))
        ));
        assert!(matches!(
            database.remove("a/b"),
            Err(PkgError::InvalidName(_))
        ));
    }

    #[test]
    fn leaves_no_temporary_files_behind() {
        let (dir, database) = open();
        database
            .install(&package("a", "1.0.0", &[]))
            .expect("install");
        let leftovers = fs::read_dir(dir.path().join("db"))
            .expect("read dir")
            .flatten()
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "tmp"))
            .count();
        assert_eq!(leftovers, 0);
    }
}
