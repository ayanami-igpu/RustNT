//! Wine prefixes: one isolated Windows environment per application (or group
//! of applications), stored under a root directory with a small metadata
//! file.

use std::fs;
use std::path::{Path, PathBuf};

use rustnt_config::{Document, Value};

use crate::{io_error, CompatError};

/// Prefix architecture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arch {
    /// 32-bit only prefix.
    Win32,
    /// 64-bit prefix that also runs 32-bit programs.
    Win64,
}

impl Arch {
    /// The value for `WINEARCH`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Win32 => "win32",
            Self::Win64 => "win64",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "win32" => Some(Self::Win32),
            "win64" => Some(Self::Win64),
            _ => None,
        }
    }
}

/// Windows version the prefix reports to programs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsVersion {
    /// Windows 7.
    Win7,
    /// Windows 10.
    Win10,
    /// Windows 11.
    Win11,
}

impl WindowsVersion {
    /// Short name, also the winetricks verb that sets the version.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Win7 => "win7",
            Self::Win10 => "win10",
            Self::Win11 => "win11",
        }
    }

    /// Parses `win7`, `win10` or `win11`.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "win7" => Some(Self::Win7),
            "win10" => Some(Self::Win10),
            "win11" => Some(Self::Win11),
            _ => None,
        }
    }
}

/// Which runner a prefix is meant for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunnerKind {
    /// Plain Wine.
    Wine,
    /// Proton (Valve's Wine distribution).
    Proton,
}

impl RunnerKind {
    /// Short name used in data files.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Wine => "wine",
            Self::Proton => "proton",
        }
    }

    /// Parses `wine` or `proton`.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "wine" => Some(Self::Wine),
            "proton" => Some(Self::Proton),
            _ => None,
        }
    }
}

/// Settings of a prefix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrefixSpec {
    /// Name: 1-40 characters from `a-z 0-9 _ -`.
    pub name: String,
    /// Architecture.
    pub arch: Arch,
    /// Reported Windows version.
    pub windows_version: WindowsVersion,
    /// Runner the prefix is used with.
    pub runner: RunnerKind,
    /// Use DXVK (Direct3D 9-11 over Vulkan).
    pub dxvk: bool,
    /// Use VKD3D-Proton (Direct3D 12 over Vulkan).
    pub vkd3d: bool,
    /// Use eventfd-based synchronization (faster, needs a recent kernel).
    pub esync: bool,
}

impl PrefixSpec {
    /// A 64-bit Windows 10 prefix with Wine and no extras.
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            arch: Arch::Win64,
            windows_version: WindowsVersion::Win10,
            runner: RunnerKind::Wine,
            dxvk: false,
            vkd3d: false,
            esync: true,
        }
    }
}

/// Checks a prefix name.
pub fn validate_name(name: &str) -> Result<(), CompatError> {
    let valid = !name.is_empty()
        && name.len() <= 40
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    if valid {
        Ok(())
    } else {
        Err(CompatError::Invalid(format!(
            "prefix name '{name}': use 1-40 characters from a-z, 0-9, '_' and '-'"
        )))
    }
}

/// A prefix on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prefix {
    /// Its settings.
    pub spec: PrefixSpec,
    /// Its directory.
    pub path: PathBuf,
}

impl Prefix {
    /// Environment variables for running a program in this prefix.
    pub fn launch_env(&self) -> Vec<(String, String)> {
        let mut env = vec![
            ("WINEPREFIX".to_string(), self.path.display().to_string()),
            ("WINEARCH".to_string(), self.spec.arch.as_str().to_string()),
            ("WINEDEBUG".to_string(), "-all".to_string()),
            (
                "WINEESYNC".to_string(),
                if self.spec.esync { "1" } else { "0" }.to_string(),
            ),
        ];
        let mut overrides = Vec::new();
        if self.spec.dxvk {
            overrides.push("d3d9,d3d10core,d3d11,dxgi=n,b");
        }
        if self.spec.vkd3d {
            overrides.push("d3d12,d3d12core=n,b");
        }
        if !overrides.is_empty() {
            env.push(("WINEDLLOVERRIDES".to_string(), overrides.join(";")));
        }
        env
    }
}

/// A directory holding prefixes.
#[derive(Debug, Clone)]
pub struct PrefixStore {
    root: PathBuf,
}

const METADATA_FILE: &str = "prefix.toml";

impl PrefixStore {
    /// Uses `root` as the store; it is created when the first prefix is.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// `$XDG_DATA_HOME/rustnt/prefixes`, or `~/.local/share/rustnt/prefixes`.
    pub fn default_root() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
        Some(base.join("rustnt/prefixes"))
    }

    fn dir(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    /// Creates a prefix directory with its metadata. Wine populates it on the
    /// first run (`wineboot`).
    pub fn create(&self, spec: PrefixSpec) -> Result<Prefix, CompatError> {
        validate_name(&spec.name)?;
        let path = self.dir(&spec.name);
        if path.exists() {
            return Err(CompatError::AlreadyExists(spec.name));
        }
        fs::create_dir_all(&path).map_err(|e| io_error("create", &path, e))?;
        let mut document = Document::new();
        document.set("prefix", "name", Value::String(spec.name.clone()));
        document.set(
            "prefix",
            "arch",
            Value::String(spec.arch.as_str().to_string()),
        );
        document.set(
            "prefix",
            "windows_version",
            Value::String(spec.windows_version.as_str().to_string()),
        );
        document.set(
            "prefix",
            "runner",
            Value::String(spec.runner.as_str().to_string()),
        );
        document.set("prefix", "dxvk", Value::Bool(spec.dxvk));
        document.set("prefix", "vkd3d", Value::Bool(spec.vkd3d));
        document.set("prefix", "esync", Value::Bool(spec.esync));
        let file = path.join(METADATA_FILE);
        if let Err(error) = fs::write(&file, document.render()) {
            let _ = fs::remove_dir_all(&path);
            return Err(io_error("write", &file, error));
        }
        Ok(Prefix { spec, path })
    }

    /// Loads a prefix by name.
    pub fn load(&self, name: &str) -> Result<Prefix, CompatError> {
        validate_name(name)?;
        let path = self.dir(name);
        let file = path.join(METADATA_FILE);
        let text = fs::read_to_string(&file).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                CompatError::NotFound(name.to_string())
            } else {
                io_error("read", &file, e)
            }
        })?;
        let document = rustnt_config::parse(&text)
            .map_err(|e| CompatError::Parse(format!("{}: {e}", file.display())))?;
        let text_field = |key: &str| {
            document
                .get_str("prefix", key)
                .ok_or_else(|| CompatError::Parse(format!("{}: missing '{key}'", file.display())))
        };
        let bad = |key: &str, value: &str| {
            CompatError::Parse(format!("{}: invalid {key} '{value}'", file.display()))
        };
        let arch_text = text_field("arch")?;
        let version_text = text_field("windows_version")?;
        let runner_text = text_field("runner")?;
        let spec = PrefixSpec {
            name: name.to_string(),
            arch: Arch::parse(arch_text).ok_or_else(|| bad("arch", arch_text))?,
            windows_version: WindowsVersion::parse(version_text)
                .ok_or_else(|| bad("windows_version", version_text))?,
            runner: RunnerKind::parse(runner_text).ok_or_else(|| bad("runner", runner_text))?,
            dxvk: document.get_bool("prefix", "dxvk").unwrap_or(false),
            vkd3d: document.get_bool("prefix", "vkd3d").unwrap_or(false),
            esync: document.get_bool("prefix", "esync").unwrap_or(true),
        };
        Ok(Prefix { spec, path })
    }

    /// Names of all prefixes, sorted. Directories without valid metadata are
    /// skipped.
    pub fn list(&self) -> Result<Vec<String>, CompatError> {
        if !self.root.exists() {
            return Ok(Vec::new());
        }
        let mut names = Vec::new();
        for entry in fs::read_dir(&self.root).map_err(|e| io_error("list", &self.root, e))? {
            let entry = entry.map_err(|e| io_error("list", &self.root, e))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if self.load(&name).is_ok() {
                names.push(name);
            }
        }
        names.sort();
        Ok(names)
    }

    /// Deletes a prefix and everything in it. Only directories that carry
    /// this store's metadata file are removed.
    pub fn remove(&self, name: &str) -> Result<(), CompatError> {
        self.load(name)?;
        let path = self.dir(name);
        fs::remove_dir_all(&path).map_err(|e| io_error("delete", &path, e))
    }

    /// The store directory.
    pub fn root(&self) -> &Path {
        &self.root
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_testutil::TempDir;

    #[test]
    fn names_are_validated() {
        for bad in ["", "Upper", "a b", "../x", "a/b", &"x".repeat(41)] {
            assert!(validate_name(bad).is_err(), "{bad:?}");
        }
        assert!(validate_name("office-2019_a").is_ok());
    }

    #[test]
    fn create_load_list_remove_round_trip() {
        let dir = TempDir::new("prefix-store").expect("tempdir");
        let store = PrefixStore::new(dir.path().join("prefixes"));
        assert!(store.list().expect("empty").is_empty());

        let mut spec = PrefixSpec::new("games");
        spec.dxvk = true;
        spec.vkd3d = true;
        spec.runner = RunnerKind::Proton;
        spec.windows_version = WindowsVersion::Win11;
        let created = store.create(spec.clone()).expect("create");
        assert!(created.path.join("prefix.toml").is_file());

        assert_eq!(store.load("games").expect("load").spec, spec);
        assert!(matches!(
            store.create(spec),
            Err(CompatError::AlreadyExists(_))
        ));
        store.create(PrefixSpec::new("office")).expect("second");
        assert_eq!(store.list().expect("list"), vec!["games", "office"]);

        store.remove("games").expect("remove");
        assert!(matches!(store.load("games"), Err(CompatError::NotFound(_))));
        assert!(matches!(
            store.remove("games"),
            Err(CompatError::NotFound(_))
        ));
    }

    #[test]
    fn remove_refuses_directories_without_metadata() {
        let dir = TempDir::new("prefix-safe").expect("tempdir");
        let store = PrefixStore::new(dir.path());
        std::fs::create_dir(dir.path().join("precious")).expect("mkdir");
        dir.write("precious/file.txt", "keep me").expect("write");
        assert!(store.remove("precious").is_err());
        assert!(dir.path().join("precious/file.txt").exists());
        assert!(store.remove("../etc").is_err());
    }

    #[test]
    fn corrupt_metadata_is_reported_and_skipped_in_listings() {
        let dir = TempDir::new("prefix-corrupt").expect("tempdir");
        let store = PrefixStore::new(dir.path());
        dir.write(
            "broken/prefix.toml",
            "[prefix]\narch = \"win128\"\nwindows_version = \"win10\"\nrunner = \"wine\"\n",
        )
        .expect("write");
        assert!(matches!(store.load("broken"), Err(CompatError::Parse(_))));
        assert!(store.list().expect("list").is_empty());
    }

    #[test]
    fn launch_environment_reflects_graphics_settings() {
        let plain = Prefix {
            spec: PrefixSpec::new("p"),
            path: PathBuf::from("/data/p"),
        };
        let env = plain.launch_env();
        assert!(env.contains(&("WINEPREFIX".to_string(), "/data/p".to_string())));
        assert!(env.contains(&("WINEARCH".to_string(), "win64".to_string())));
        assert!(env.contains(&("WINEESYNC".to_string(), "1".to_string())));
        assert!(!env.iter().any(|(k, _)| k == "WINEDLLOVERRIDES"));

        let mut spec = PrefixSpec::new("p");
        spec.dxvk = true;
        spec.vkd3d = true;
        spec.esync = false;
        let env = Prefix {
            spec,
            path: PathBuf::from("/data/p"),
        }
        .launch_env();
        let overrides = env
            .iter()
            .find(|(k, _)| k == "WINEDLLOVERRIDES")
            .expect("overrides");
        assert_eq!(
            overrides.1,
            "d3d9,d3d10core,d3d11,dxgi=n,b;d3d12,d3d12core=n,b"
        );
        assert!(env.contains(&("WINEESYNC".to_string(), "0".to_string())));
    }
}
