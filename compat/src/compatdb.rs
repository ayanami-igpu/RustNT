//! Compatibility database: what is known about running specific Windows
//! programs. The data file is maintained by people who tested the programs;
//! this module only reads it.
//!
//! ```toml
//! [app.example-editor]
//! name = "Example Editor"
//! exe = ["editor.exe", "editor64.exe"]
//! rating = "gold"
//! runner = "wine"
//! windows_version = "win10"
//! dxvk = false
//! vkd3d = false
//! verbs = ["corefonts"]
//! vm_required = false
//! notes = "Needs corefonts for menus."
//! ```

use std::collections::BTreeMap;
use std::path::Path;

use crate::prefix::{RunnerKind, WindowsVersion};
use crate::CompatError;

/// How well a program works, from best to worst.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rating {
    /// Does not start or is unusable.
    Borked,
    /// Runs with serious problems.
    Bronze,
    /// Runs with minor problems.
    Silver,
    /// Runs well after small tweaks.
    Gold,
    /// Runs perfectly out of the box.
    Platinum,
}

impl Rating {
    /// Parses a lowercase rating name.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "borked" => Some(Self::Borked),
            "bronze" => Some(Self::Bronze),
            "silver" => Some(Self::Silver),
            "gold" => Some(Self::Gold),
            "platinum" => Some(Self::Platinum),
            _ => None,
        }
    }

    /// The lowercase name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Borked => "borked",
            Self::Bronze => "bronze",
            Self::Silver => "silver",
            Self::Gold => "gold",
            Self::Platinum => "platinum",
        }
    }
}

/// What is known about one program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppRecord {
    /// Identifier (the part after `app.`).
    pub id: String,
    /// Display name.
    pub name: String,
    /// Executable file names, lowercase.
    pub exe_names: Vec<String>,
    /// How well it works.
    pub rating: Rating,
    /// Recommended runner.
    pub runner: RunnerKind,
    /// Windows version to report.
    pub windows_version: WindowsVersion,
    /// Needs DXVK.
    pub dxvk: bool,
    /// Needs VKD3D-Proton.
    pub vkd3d: bool,
    /// Winetricks verbs to install first.
    pub verbs: Vec<String>,
    /// The program must run in a virtual machine.
    pub vm_required: bool,
    /// Free-form notes for the user.
    pub notes: String,
}

/// The loaded database.
#[derive(Debug, Clone, Default)]
pub struct CompatDb {
    records: BTreeMap<String, AppRecord>,
}

impl CompatDb {
    /// Parses database text.
    pub fn parse(text: &str) -> Result<Self, CompatError> {
        let document = rustnt_config::parse(text).map_err(|e| CompatError::Parse(e.to_string()))?;
        let mut records = BTreeMap::new();
        for (section, _) in document.sections() {
            let Some(id) = section.strip_prefix("app.") else {
                continue;
            };
            let field = |key: &str| {
                document
                    .get_str(section, key)
                    .ok_or_else(|| CompatError::Parse(format!("[{section}] is missing '{key}'")))
            };
            let bad = |key: &str, value: &str| {
                CompatError::Parse(format!("[{section}] has invalid {key} '{value}'"))
            };
            let rating_text = field("rating")?;
            let runner_text = document.get_str(section, "runner").unwrap_or("wine");
            let version_text = document
                .get_str(section, "windows_version")
                .unwrap_or("win10");
            let exe_names: Vec<String> = document
                .get_string_array(section, "exe")
                .ok_or_else(|| CompatError::Parse(format!("[{section}] is missing 'exe'")))?
                .into_iter()
                .map(str::to_lowercase)
                .collect();
            if exe_names.is_empty() {
                return Err(CompatError::Parse(format!(
                    "[{section}] has an empty 'exe' list"
                )));
            }
            let record = AppRecord {
                id: id.to_string(),
                name: field("name")?.to_string(),
                exe_names,
                rating: Rating::parse(rating_text).ok_or_else(|| bad("rating", rating_text))?,
                runner: RunnerKind::parse(runner_text).ok_or_else(|| bad("runner", runner_text))?,
                windows_version: WindowsVersion::parse(version_text)
                    .ok_or_else(|| bad("windows_version", version_text))?,
                dxvk: document.get_bool(section, "dxvk").unwrap_or(false),
                vkd3d: document.get_bool(section, "vkd3d").unwrap_or(false),
                verbs: document
                    .get_string_array(section, "verbs")
                    .unwrap_or_default()
                    .into_iter()
                    .map(str::to_string)
                    .collect(),
                vm_required: document.get_bool(section, "vm_required").unwrap_or(false),
                notes: document.get_str(section, "notes").unwrap_or("").to_string(),
            };
            records.insert(id.to_string(), record);
        }
        Ok(Self { records })
    }

    /// Loads a database file.
    pub fn load(path: &Path) -> Result<Self, CompatError> {
        let text = std::fs::read_to_string(path).map_err(|e| crate::io_error("read", path, e))?;
        Self::parse(&text)
    }

    /// Finds a record by executable file name (case-insensitive; a path is
    /// reduced to its last component, with either `/` or `\` separators).
    pub fn find_by_exe(&self, exe: &str) -> Option<&AppRecord> {
        let file = exe.rsplit(['/', '\\']).next().unwrap_or(exe).to_lowercase();
        self.records
            .values()
            .find(|record| record.exe_names.contains(&file))
    }

    /// Looks up a record by id.
    pub fn get(&self, id: &str) -> Option<&AppRecord> {
        self.records.get(id)
    }

    /// Number of records.
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Returns true if there are no records.
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}

#[cfg(test)]
pub(crate) const SAMPLE: &str = r#"
[app.example-editor]
name = "Example Editor"
exe = ["Editor.exe", "editor64.exe"]
rating = "gold"
runner = "wine"
windows_version = "win7"
verbs = ["corefonts", "vcrun2019"]
notes = "Needs corefonts."

[app.example-game]
name = "Example Game"
exe = ["game.exe"]
rating = "silver"
runner = "proton"
dxvk = true
vkd3d = true

[app.example-driver-tool]
name = "Example Driver Tool"
exe = ["drivertool.exe"]
rating = "borked"
vm_required = true
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_records_with_defaults() {
        let db = CompatDb::parse(SAMPLE).expect("parse");
        assert_eq!(db.len(), 3);
        let editor = db.get("example-editor").expect("editor");
        assert_eq!(editor.rating, Rating::Gold);
        assert_eq!(editor.windows_version, WindowsVersion::Win7);
        assert_eq!(editor.verbs, vec!["corefonts", "vcrun2019"]);
        assert_eq!(editor.exe_names, vec!["editor.exe", "editor64.exe"]);
        let game = db.get("example-game").expect("game");
        assert_eq!(game.runner, RunnerKind::Proton);
        assert!(game.dxvk && game.vkd3d);
        assert_eq!(game.windows_version, WindowsVersion::Win10, "default");
        assert!(db.get("example-driver-tool").expect("tool").vm_required);
    }

    #[test]
    fn finds_records_by_executable_name() {
        let db = CompatDb::parse(SAMPLE).expect("parse");
        for exe in [
            "editor.exe",
            "EDITOR.EXE",
            "C:\\Apps\\Editor\\Editor.exe",
            "/mnt/a/editor64.exe",
        ] {
            assert_eq!(
                db.find_by_exe(exe).map(|r| r.id.as_str()),
                Some("example-editor"),
                "{exe}"
            );
        }
        assert!(db.find_by_exe("unknown.exe").is_none());
    }

    #[test]
    fn rejects_invalid_records() {
        let cases = [
            "[app.a]\nname = \"A\"\nexe = [\"a.exe\"]\nrating = \"great\"\n",
            "[app.a]\nname = \"A\"\nexe = [\"a.exe\"]\n",
            "[app.a]\nname = \"A\"\nrating = \"gold\"\n",
            "[app.a]\nname = \"A\"\nexe = []\nrating = \"gold\"\n",
            "[app.a]\nexe = [\"a.exe\"]\nrating = \"gold\"\n",
            "[app.a]\nname = \"A\"\nexe = [\"a.exe\"]\nrating = \"gold\"\nrunner = \"dosbox\"\n",
            "this is not toml",
        ];
        for case in cases {
            assert!(CompatDb::parse(case).is_err(), "{case}");
        }
        assert!(CompatDb::parse("").expect("empty").is_empty());
    }

    #[test]
    fn ratings_are_ordered_and_named() {
        assert!(Rating::Platinum > Rating::Gold && Rating::Bronze > Rating::Borked);
        for rating in [
            Rating::Borked,
            Rating::Bronze,
            Rating::Silver,
            Rating::Gold,
            Rating::Platinum,
        ] {
            assert_eq!(Rating::parse(rating.as_str()), Some(rating));
        }
    }
}
