//! Service definition files.
//!
//! ```toml
//! [service]
//! name = "example"
//! description = "Example service"
//! exec = "/usr/lib/rustnt/example"
//! args = ["--flag"]
//! restart = "on-failure"      # never | on-failure | always
//! restart_delay_ms = 1000
//! max_restarts = 5
//!
//! [dependencies]
//! requires = ["other"]        # must be running; also orders startup
//! after = ["optional-one"]    # ordering only, ignored when not defined
//! ```

use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use rustnt_config::{self as config, Document, Value};

use crate::error::ServiceError;

/// When a service is restarted after it exits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartPolicy {
    /// Never restart.
    Never,
    /// Restart only after a non-zero exit.
    OnFailure,
    /// Restart after every exit.
    Always,
}

impl FromStr for RestartPolicy {
    type Err = ServiceError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "never" => Ok(Self::Never),
            "on-failure" => Ok(Self::OnFailure),
            "always" => Ok(Self::Always),
            other => Err(invalid(
                "restart",
                &format!("'{other}' is not one of never, on-failure, always"),
            )),
        }
    }
}

/// A parsed service definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceDefinition {
    /// Unique service name.
    pub name: String,
    /// Human-readable description.
    pub description: String,
    /// Program to run.
    pub exec: String,
    /// Program arguments.
    pub args: Vec<String>,
    /// Restart behavior.
    pub restart: RestartPolicy,
    /// Delay before a restart, in milliseconds.
    pub restart_delay_ms: u64,
    /// Maximum number of automatic restarts.
    pub max_restarts: u32,
    /// Services that must be running before this one starts.
    pub requires: Vec<String>,
    /// Services that should start first when they exist.
    pub after: Vec<String>,
}

impl ServiceDefinition {
    /// Parses definition text.
    pub fn parse(text: &str) -> Result<Self, ServiceError> {
        let document = config::parse(text)?;

        let name = required_str(&document, "service", "name")?;
        validate_name(&name)?;
        let exec = required_str(&document, "service", "exec")?;
        let description = document
            .get_str("service", "description")
            .unwrap_or("")
            .to_string();
        let restart = match document.get_str("service", "restart") {
            Some(value) => value.parse()?,
            None => RestartPolicy::Never,
        };
        let max_restarts = u32::try_from(unsigned(&document, "max_restarts", 5)?)
            .map_err(|_| invalid("max_restarts", "value is too large"))?;

        let requires = string_list(&document, "dependencies", "requires")?;
        let after = string_list(&document, "dependencies", "after")?;
        for dependency in requires.iter().chain(&after) {
            validate_name(dependency)?;
        }

        Ok(Self {
            name,
            description,
            exec,
            args: string_list(&document, "service", "args")?,
            restart,
            restart_delay_ms: unsigned(&document, "restart_delay_ms", 1000)?,
            max_restarts,
            requires,
            after,
        })
    }

    /// Loads every `*.service` file in a directory, sorted by file name.
    pub fn load_dir(dir: impl AsRef<Path>) -> Result<Vec<Self>, ServiceError> {
        let dir = dir.as_ref();
        let entries = fs::read_dir(dir).map_err(|source| ServiceError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "service"))
            .collect();
        paths.sort();

        paths
            .iter()
            .map(|path| {
                let text = fs::read_to_string(path).map_err(|source| ServiceError::Io {
                    path: path.clone(),
                    source,
                })?;
                Self::parse(&text).map_err(|error| ServiceError::File {
                    path: path.clone(),
                    error: Box::new(error),
                })
            })
            .collect()
    }
}

fn invalid(key: &str, reason: &str) -> ServiceError {
    ServiceError::InvalidValue {
        key: key.to_string(),
        reason: reason.to_string(),
    }
}

fn required_str(
    document: &Document,
    section: &'static str,
    key: &'static str,
) -> Result<String, ServiceError> {
    match document.get_str(section, key) {
        Some(value) if !value.trim().is_empty() => Ok(value.to_string()),
        _ => Err(ServiceError::MissingKey { section, key }),
    }
}

fn unsigned(document: &Document, key: &str, default: u64) -> Result<u64, ServiceError> {
    match document.get("service", key) {
        None => Ok(default),
        Some(Value::Integer(number)) => {
            u64::try_from(*number).map_err(|_| invalid(key, "must not be negative"))
        }
        Some(_) => Err(invalid(key, "must be an integer")),
    }
}

fn string_list(document: &Document, section: &str, key: &str) -> Result<Vec<String>, ServiceError> {
    match document.get(section, key) {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| {
                item.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| invalid(key, "must be an array of strings"))
            })
            .collect(),
        Some(_) => Err(invalid(key, "must be an array of strings")),
    }
}

fn validate_name(name: &str) -> Result<(), ServiceError> {
    let valid = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'));
    if valid {
        Ok(())
    } else {
        Err(invalid(
            "name",
            &format!("'{name}' must be 1-64 characters of letters, digits, '-', '_' or '.'"),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_testutil::TempDir;

    const FULL: &str = r#"
[service]
name = "logd"
description = "Logging daemon"
exec = "/usr/lib/rustnt/logd"
args = ["--verbose", "--json"]
restart = "on-failure"
restart_delay_ms = 250
max_restarts = 3

[dependencies]
requires = ["storage"]
after = ["network"]
"#;

    #[test]
    fn parses_a_full_definition() {
        let definition = ServiceDefinition::parse(FULL).expect("parses");
        assert_eq!(definition.name, "logd");
        assert_eq!(definition.description, "Logging daemon");
        assert_eq!(definition.exec, "/usr/lib/rustnt/logd");
        assert_eq!(definition.args, vec!["--verbose", "--json"]);
        assert_eq!(definition.restart, RestartPolicy::OnFailure);
        assert_eq!(definition.restart_delay_ms, 250);
        assert_eq!(definition.max_restarts, 3);
        assert_eq!(definition.requires, vec!["storage"]);
        assert_eq!(definition.after, vec!["network"]);
    }

    #[test]
    fn applies_defaults() {
        let definition =
            ServiceDefinition::parse("[service]\nname = \"a\"\nexec = \"/bin/true\"\n")
                .expect("parses");
        assert_eq!(definition.restart, RestartPolicy::Never);
        assert_eq!(definition.restart_delay_ms, 1000);
        assert_eq!(definition.max_restarts, 5);
        assert!(definition.args.is_empty());
        assert!(definition.requires.is_empty());
    }

    #[test]
    fn rejects_invalid_definitions() {
        assert!(matches!(
            ServiceDefinition::parse("[service]\nname = \"a\"\n"),
            Err(ServiceError::MissingKey { key: "exec", .. })
        ));
        assert!(matches!(
            ServiceDefinition::parse("[service]\nname = \"bad name\"\nexec = \"x\"\n"),
            Err(ServiceError::InvalidValue { .. })
        ));
        assert!(matches!(
            ServiceDefinition::parse(
                "[service]\nname = \"a\"\nexec = \"x\"\nrestart = \"sometimes\"\n"
            ),
            Err(ServiceError::InvalidValue { .. })
        ));
        assert!(matches!(
            ServiceDefinition::parse("[service]\nname = \"a\"\nexec = \"x\"\nmax_restarts = -1\n"),
            Err(ServiceError::InvalidValue { .. })
        ));
        assert!(matches!(
            ServiceDefinition::parse("[service]\nname = \"a\"\nexec = \"x\"\nargs = \"flat\"\n"),
            Err(ServiceError::InvalidValue { .. })
        ));
        assert!(matches!(
            ServiceDefinition::parse("not valid"),
            Err(ServiceError::Parse(_))
        ));
    }

    #[test]
    fn loads_a_directory_in_file_name_order() {
        let dir = TempDir::new("rustnt-services-load").expect("temp dir");
        dir.write("b.service", "[service]\nname = \"b\"\nexec = \"x\"\n")
            .expect("write b");
        dir.write("a.service", "[service]\nname = \"a\"\nexec = \"x\"\n")
            .expect("write a");
        dir.write("notes.txt", "ignored").expect("write notes");

        let definitions = ServiceDefinition::load_dir(dir.path()).expect("loads");
        let names: Vec<&str> = definitions.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, vec!["a", "b"]);
    }

    #[test]
    fn directory_errors_name_the_file() {
        let dir = TempDir::new("rustnt-services-bad").expect("temp dir");
        dir.write("broken.service", "[service]\nname = \"a\"\n")
            .expect("write");
        let error = ServiceDefinition::load_dir(dir.path()).expect_err("broken file");
        assert!(matches!(error, ServiceError::File { .. }));
        assert!(error.to_string().contains("broken.service"));
    }
}
