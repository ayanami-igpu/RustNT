//! Desktop entry (`.desktop`) parsing and application discovery.
//!
//! Follows the freedesktop Desktop Entry Specification for the keys the
//! launcher needs: `Type`, `Name`, `Comment`, `Exec`, `Icon`, `Categories`,
//! `Keywords`, `Terminal`, `NoDisplay` and `Hidden`. Localized keys such as
//! `Name[de]` are ignored.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Errors produced while reading desktop entries.
#[derive(Debug)]
pub enum LauncherError {
    /// A required key is missing.
    MissingKey(&'static str),
    /// The `Exec` line cannot be split into a command.
    InvalidExec(String),
    /// Reading a file or directory failed.
    Io {
        /// Path involved.
        path: PathBuf,
        /// Underlying error.
        source: io::Error,
    },
}

impl fmt::Display for LauncherError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingKey(key) => write!(f, "desktop entry is missing '{key}'"),
            Self::InvalidExec(reason) => write!(f, "invalid Exec line: {reason}"),
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
        }
    }
}

impl std::error::Error for LauncherError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// An installed application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppEntry {
    /// Desktop file name without `.desktop`, for example `org.example.Notes`.
    pub id: String,
    /// Display name.
    pub name: String,
    /// One-line description.
    pub comment: String,
    /// Program and arguments with field codes removed.
    pub exec: Vec<String>,
    /// Icon name or path.
    pub icon: Option<String>,
    /// Menu categories, for example `Office`.
    pub categories: Vec<String>,
    /// Extra search terms.
    pub keywords: Vec<String>,
    /// Whether the program needs a terminal window.
    pub terminal: bool,
}

/// Parses one desktop file.
///
/// Returns `Ok(None)` for entries that must not be shown: other types than
/// `Application`, and entries marked `NoDisplay` or `Hidden`.
pub fn parse_desktop_entry(id: &str, text: &str) -> Result<Option<AppEntry>, LauncherError> {
    let mut keys: BTreeMap<&str, &str> = BTreeMap::new();
    let mut in_entry = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
        } else if in_entry {
            if let Some((key, value)) = line.split_once('=') {
                keys.entry(key.trim()).or_insert_with(|| value.trim());
            }
        }
    }

    let flag = |key: &str| keys.get(key).is_some_and(|value| *value == "true");
    if keys.get("Type").copied().unwrap_or("Application") != "Application"
        || flag("NoDisplay")
        || flag("Hidden")
    {
        return Ok(None);
    }

    let name = keys
        .get("Name")
        .filter(|name| !name.is_empty())
        .ok_or(LauncherError::MissingKey("Name"))?;
    let exec_line = keys.get("Exec").ok_or(LauncherError::MissingKey("Exec"))?;
    let exec = split_exec(exec_line)?;
    let list = |key: &str| -> Vec<String> {
        keys.get(key)
            .map(|value| {
                value
                    .split(';')
                    .map(str::trim)
                    .filter(|item| !item.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    };

    Ok(Some(AppEntry {
        id: id.to_string(),
        name: (*name).to_string(),
        comment: keys.get("Comment").copied().unwrap_or("").to_string(),
        exec,
        icon: keys
            .get("Icon")
            .filter(|icon| !icon.is_empty())
            .map(|icon| (*icon).to_string()),
        categories: list("Categories"),
        keywords: list("Keywords"),
        terminal: flag("Terminal"),
    }))
}

/// Splits an `Exec` value into program and arguments: double quotes group
/// words (with `\"`, `\\`, `` \` `` and `\$` escapes) and field codes such as
/// `%f` and `%U` are removed. `%%` becomes a literal `%`.
fn split_exec(exec: &str) -> Result<Vec<String>, LauncherError> {
    let mut words: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut started = false;
    let mut in_quotes = false;
    let mut characters = exec.chars();

    while let Some(ch) = characters.next() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                started = true;
            }
            '\\' if in_quotes => match characters.next() {
                Some(escaped @ ('"' | '\\' | '`' | '$')) => current.push(escaped),
                Some(other) => {
                    current.push('\\');
                    current.push(other);
                }
                None => return Err(LauncherError::InvalidExec("trailing backslash".to_string())),
            },
            ch if ch.is_whitespace() && !in_quotes => {
                if started {
                    words.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            other => {
                current.push(other);
                started = true;
            }
        }
    }
    if in_quotes {
        return Err(LauncherError::InvalidExec("unterminated quote".to_string()));
    }
    if started {
        words.push(current);
    }

    let words: Vec<String> = words
        .into_iter()
        .filter_map(|word| {
            let stripped = strip_field_codes(&word);
            (!stripped.is_empty() || word.is_empty()).then_some(stripped)
        })
        .collect();
    if words.is_empty() || words[0].is_empty() {
        return Err(LauncherError::InvalidExec("no program".to_string()));
    }
    Ok(words)
}

fn strip_field_codes(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    let mut characters = word.chars().peekable();
    while let Some(ch) = characters.next() {
        if ch != '%' {
            out.push(ch);
            continue;
        }
        match characters.peek() {
            Some('%') => {
                out.push('%');
                characters.next();
            }
            Some(code) if "fFuUdDnNickvm".contains(*code) => {
                characters.next();
            }
            _ => out.push('%'),
        }
    }
    out
}

/// The result of scanning application directories.
#[derive(Debug, Default)]
pub struct ScanReport {
    /// Visible applications sorted by name; earlier directories win when two
    /// files have the same id.
    pub apps: Vec<AppEntry>,
    /// Files that could not be used, with the reason.
    pub skipped: Vec<(PathBuf, String)>,
}

/// Returns the standard application directories in priority order:
/// `$XDG_DATA_HOME/applications` (default `~/.local/share/applications`),
/// then each of `$XDG_DATA_DIRS` (default `/usr/local/share:/usr/share`).
pub fn application_dirs(
    data_home: Option<&str>,
    home: Option<&str>,
    data_dirs: Option<&str>,
) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    match (
        data_home.filter(|value| !value.is_empty()),
        home.filter(|value| !value.is_empty()),
    ) {
        (Some(data_home), _) => dirs.push(Path::new(data_home).join("applications")),
        (None, Some(home)) => dirs.push(Path::new(home).join(".local/share/applications")),
        (None, None) => {}
    }
    let data_dirs = data_dirs
        .filter(|value| !value.is_empty())
        .unwrap_or("/usr/local/share:/usr/share");
    dirs.extend(
        data_dirs
            .split(':')
            .filter(|dir| !dir.is_empty())
            .map(|dir| Path::new(dir).join("applications")),
    );
    dirs
}

/// Reads every `*.desktop` file directly inside the given directories.
/// Missing directories are skipped; unusable files are reported in
/// [`ScanReport::skipped`] and do not stop the scan.
pub fn scan_directories(dirs: &[PathBuf]) -> ScanReport {
    let mut report = ScanReport::default();
    let mut seen: BTreeSet<String> = BTreeSet::new();

    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "desktop")
            })
            .collect();
        paths.sort();

        for path in paths {
            let Some(id) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            if seen.contains(id) {
                continue;
            }
            let text = match fs::read_to_string(&path) {
                Ok(text) => text,
                Err(error) => {
                    report.skipped.push((path.clone(), error.to_string()));
                    continue;
                }
            };
            match parse_desktop_entry(id, &text) {
                Ok(Some(app)) => {
                    seen.insert(app.id.clone());
                    report.apps.push(app);
                }
                Ok(None) => {
                    // Hidden entries still shadow lower-priority ones.
                    seen.insert(id.to_string());
                }
                Err(error) => report.skipped.push((path.clone(), error.to_string())),
            }
        }
    }
    report
        .apps
        .sort_by_cached_key(|app| (app.name.to_lowercase(), app.id.clone()));
    report
}

/// Maps an application to one menu group for the launcher grid.
fn primary_category(app: &AppEntry) -> &'static str {
    const GROUPS: [(&str, &str); 14] = [
        ("Development", "Development"),
        ("Office", "Office"),
        ("Graphics", "Graphics"),
        ("AudioVideo", "Media"),
        ("Audio", "Media"),
        ("Video", "Media"),
        ("Game", "Games"),
        ("Network", "Internet"),
        ("WebBrowser", "Internet"),
        ("Education", "Education"),
        ("Science", "Education"),
        ("Settings", "Settings"),
        ("System", "System"),
        ("Utility", "Utilities"),
    ];
    GROUPS
        .iter()
        .find(|(category, _)| app.categories.iter().any(|own| own == category))
        .map_or("Other", |(_, group)| *group)
}

/// Groups applications for the launcher grid. Groups are in name order and
/// keep the order of `apps` inside each group.
pub fn group_by_category(apps: &[AppEntry]) -> BTreeMap<&'static str, Vec<&AppEntry>> {
    let mut groups: BTreeMap<&'static str, Vec<&AppEntry>> = BTreeMap::new();
    for app in apps {
        groups.entry(primary_category(app)).or_default().push(app);
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_testutil::TempDir;

    const NOTES: &str = "\
[Desktop Entry]
Type=Application
Name=Notes
Name[de]=Notizen
Comment=Take notes
Exec=notes --new-window %U
Icon=notes
Categories=Office;Utility;
Keywords=memo;todo;
Terminal=false
";

    #[test]
    fn parses_a_desktop_entry() {
        let app = parse_desktop_entry("org.example.Notes", NOTES)
            .expect("parses")
            .expect("visible");
        assert_eq!(app.id, "org.example.Notes");
        assert_eq!(app.name, "Notes", "localized names are ignored");
        assert_eq!(app.comment, "Take notes");
        assert_eq!(app.exec, vec!["notes", "--new-window"]);
        assert_eq!(app.icon.as_deref(), Some("notes"));
        assert_eq!(app.categories, vec!["Office", "Utility"]);
        assert_eq!(app.keywords, vec!["memo", "todo"]);
        assert!(!app.terminal);
    }

    #[test]
    fn hidden_entries_and_other_types_are_skipped() {
        for extra in ["NoDisplay=true", "Hidden=true", "Type=Link"] {
            let text = format!("{NOTES}{extra}\n").replace("Type=Application\n", "");
            let text = if extra.starts_with("Type") {
                text
            } else {
                format!("{text}Type=Application\n")
            };
            assert_eq!(
                parse_desktop_entry("x", &text).expect("parses"),
                None,
                "{extra}"
            );
        }
    }

    #[test]
    fn ignores_other_groups() {
        let text =
            "[Desktop Entry]\nName=Real\nExec=real\n[Desktop Action new]\nName=Fake\nExec=fake\n";
        let app = parse_desktop_entry("x", text)
            .expect("parses")
            .expect("visible");
        assert_eq!(app.name, "Real");
        assert_eq!(app.exec, vec!["real"]);
    }

    #[test]
    fn requires_name_and_exec() {
        assert!(matches!(
            parse_desktop_entry("x", "[Desktop Entry]\nExec=run\n"),
            Err(LauncherError::MissingKey("Name"))
        ));
        assert!(matches!(
            parse_desktop_entry("x", "[Desktop Entry]\nName=App\n"),
            Err(LauncherError::MissingKey("Exec"))
        ));
        assert!(matches!(
            parse_desktop_entry("x", "[Desktop Entry]\nName=App\nExec=%U\n"),
            Err(LauncherError::InvalidExec(_))
        ));
    }

    #[test]
    fn splits_exec_lines() {
        assert_eq!(
            split_exec(r#""/opt/My App/run" --title "a \"quoted\" word" %f"#).expect("splits"),
            vec!["/opt/My App/run", "--title", "a \"quoted\" word"]
        );
        assert_eq!(
            split_exec("tool --file=%f --icon=%i 100%%").expect("splits"),
            vec!["tool", "--file=", "--icon=", "100%"]
        );
        assert_eq!(
            split_exec("tool \"\" x").expect("splits"),
            vec!["tool", "", "x"]
        );
        assert!(split_exec("tool \"open").is_err());
        assert!(split_exec("   ").is_err());
    }

    #[test]
    fn builds_standard_directory_lists() {
        assert_eq!(
            application_dirs(None, Some("/home/u"), None),
            vec![
                PathBuf::from("/home/u/.local/share/applications"),
                PathBuf::from("/usr/local/share/applications"),
                PathBuf::from("/usr/share/applications"),
            ]
        );
        assert_eq!(
            application_dirs(Some("/data"), Some("/home/u"), Some("/a::/b")),
            vec![
                PathBuf::from("/data/applications"),
                PathBuf::from("/a/applications"),
                PathBuf::from("/b/applications"),
            ]
        );
        assert_eq!(application_dirs(Some(""), None, Some("")).len(), 2);
    }

    #[test]
    fn scans_directories_with_priority_and_reports_problems() {
        let user = TempDir::new("rustnt-apps-user").expect("temp dir");
        let system = TempDir::new("rustnt-apps-system").expect("temp dir");
        user.write(
            "notes.desktop",
            &NOTES.replace("Name=Notes", "Name=My Notes"),
        )
        .expect("write");
        system.write("notes.desktop", NOTES).expect("write");
        system
            .write(
                "browser.desktop",
                "[Desktop Entry]\nName=Browser\nExec=browse\nCategories=Network;\n",
            )
            .expect("write");
        system
            .write(
                "hidden.desktop",
                "[Desktop Entry]\nName=Hidden\nExec=x\nNoDisplay=true\n",
            )
            .expect("write");
        system
            .write("broken.desktop", "[Desktop Entry]\nName=Broken\n")
            .expect("write");
        system.write("readme.txt", "ignored").expect("write");

        let report = scan_directories(&[
            user.path().to_path_buf(),
            system.path().to_path_buf(),
            PathBuf::from("/nonexistent/rustnt-apps"),
        ]);
        let names: Vec<&str> = report.apps.iter().map(|app| app.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["Browser", "My Notes"],
            "user entries win; hidden ones are dropped"
        );
        assert_eq!(report.skipped.len(), 1);
        assert!(report.skipped[0].0.ends_with("broken.desktop"));
    }

    #[test]
    fn groups_apps_by_category() {
        let make = |id: &str, categories: &[&str]| AppEntry {
            id: id.to_string(),
            name: id.to_string(),
            comment: String::new(),
            exec: vec![id.to_string()],
            icon: None,
            categories: categories.iter().map(|c| c.to_string()).collect(),
            keywords: Vec::new(),
            terminal: false,
        };
        let apps = vec![
            make("ide", &["Utility", "Development"]),
            make("web", &["Network", "WebBrowser"]),
            make("calc", &["Utility"]),
            make("mystery", &[]),
        ];
        let groups = group_by_category(&apps);
        let keys: Vec<&str> = groups.keys().copied().collect();
        assert_eq!(keys, vec!["Development", "Internet", "Other", "Utilities"]);
        assert_eq!(
            groups["Development"][0].id, "ide",
            "Development wins over Utility"
        );
    }
}
