//! Typed, validated system settings.
//!
//! Every setting is declared in a schema ([`schema`]) with a type, allowed
//! range or choices, and a default. Values are addressed as `section.key`,
//! for example `dock.size`. Unknown keys and invalid values are rejected when
//! loading and when setting, so a settings file can never put the desktop in
//! an invalid state.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rustnt_config::{self as config, Document, Value};

/// What a setting may hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// `true` or `false`.
    Bool,
    /// An integer in an inclusive range.
    Int {
        /// Smallest allowed value.
        min: i64,
        /// Largest allowed value.
        max: i64,
    },
    /// One of a fixed list of strings.
    Choice(&'static [&'static str]),
    /// Free text up to a length in bytes.
    Text {
        /// Maximum length in bytes.
        max_len: usize,
    },
}

/// A setting value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingValue {
    /// A boolean.
    Bool(bool),
    /// An integer.
    Int(i64),
    /// Text, also used for choices.
    Text(String),
}

impl fmt::Display for SettingValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bool(value) => write!(f, "{value}"),
            Self::Int(value) => write!(f, "{value}"),
            Self::Text(value) => f.write_str(value),
        }
    }
}

/// Declaration of one setting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingDef {
    /// Dotted key, `section.key`.
    pub key: &'static str,
    /// Type and constraints.
    pub kind: Kind,
    /// Value used until changed.
    pub default: SettingValue,
}

/// Errors produced by this crate.
#[derive(Debug)]
pub enum SettingsError {
    /// The key is not in the schema.
    UnknownKey(String),
    /// The value has the wrong type for the key.
    TypeMismatch {
        /// Dotted key.
        key: String,
        /// The expected type.
        expected: &'static str,
    },
    /// An integer is outside the allowed range.
    OutOfRange {
        /// Dotted key.
        key: String,
        /// Smallest allowed value.
        min: i64,
        /// Largest allowed value.
        max: i64,
        /// The rejected value.
        value: i64,
    },
    /// The value is not one of the allowed choices.
    InvalidChoice {
        /// Dotted key.
        key: String,
        /// The rejected value.
        value: String,
        /// The allowed choices, comma-separated.
        options: String,
    },
    /// Text is longer than allowed.
    TooLong {
        /// Dotted key.
        key: String,
        /// Maximum length in bytes.
        max_len: usize,
    },
    /// Text could not be interpreted as a value of the right type.
    InvalidInput {
        /// Dotted key.
        key: String,
        /// The rejected text.
        text: String,
    },
    /// The settings file is not valid configuration syntax.
    Config(config::ParseError),
    /// Reading or writing the settings file failed.
    Io {
        /// Path involved.
        path: PathBuf,
        /// Underlying error.
        source: io::Error,
    },
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownKey(key) => write!(f, "unknown setting '{key}'"),
            Self::TypeMismatch { key, expected } => {
                write!(f, "setting '{key}' expects {expected}")
            }
            Self::OutOfRange {
                key,
                min,
                max,
                value,
            } => write!(
                f,
                "setting '{key}' must be between {min} and {max}, got {value}"
            ),
            Self::InvalidChoice {
                key,
                value,
                options,
            } => write!(f, "setting '{key}' must be one of {options}, got '{value}'"),
            Self::TooLong { key, max_len } => {
                write!(f, "setting '{key}' is longer than {max_len} bytes")
            }
            Self::InvalidInput { key, text } => {
                write!(f, "'{text}' is not a valid value for setting '{key}'")
            }
            Self::Config(error) => write!(f, "{error}"),
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
        }
    }
}

impl std::error::Error for SettingsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Config(error) => Some(error),
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl From<config::ParseError> for SettingsError {
    fn from(error: config::ParseError) -> Self {
        Self::Config(error)
    }
}

fn def(key: &'static str, kind: Kind, default: SettingValue) -> SettingDef {
    SettingDef { key, kind, default }
}

fn on(value: bool) -> SettingValue {
    SettingValue::Bool(value)
}

fn number(value: i64) -> SettingValue {
    SettingValue::Int(value)
}

fn text(value: &str) -> SettingValue {
    SettingValue::Text(value.to_string())
}

/// The complete list of settings.
pub fn schema() -> Vec<SettingDef> {
    vec![
        def(
            "appearance.mode",
            Kind::Choice(&["light", "dark", "auto"]),
            text("auto"),
        ),
        def(
            "appearance.theme",
            Kind::Text { max_len: 64 },
            text("ayanami-light"),
        ),
        def("appearance.animations", Kind::Bool, on(true)),
        def("desktop.count", Kind::Int { min: 1, max: 16 }, number(2)),
        def(
            "taskbar.position",
            Kind::Choice(&["bottom", "top"]),
            text("bottom"),
        ),
        def("taskbar.height", Kind::Int { min: 32, max: 96 }, number(48)),
        def("taskbar.center_items", Kind::Bool, on(true)),
        def("dock.enabled", Kind::Bool, on(true)),
        def("dock.size", Kind::Int { min: 32, max: 128 }, number(56)),
        def("dock.magnification", Kind::Bool, on(true)),
        def("dock.auto_hide", Kind::Bool, on(false)),
        def("notifications.do_not_disturb", Kind::Bool, on(false)),
        def("quick.wifi", Kind::Bool, on(true)),
        def("quick.bluetooth", Kind::Bool, on(false)),
        def("quick.airplane", Kind::Bool, on(false)),
        def("quick.night_light", Kind::Bool, on(false)),
        def("quick.volume", Kind::Int { min: 0, max: 100 }, number(50)),
        def(
            "quick.brightness",
            Kind::Int { min: 5, max: 100 },
            number(80),
        ),
    ]
}

/// A validated set of setting values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    defs: BTreeMap<&'static str, SettingDef>,
    values: BTreeMap<&'static str, SettingValue>,
}

impl Default for Settings {
    fn default() -> Self {
        Self::with_defaults()
    }
}

impl Settings {
    /// Creates settings with every value at its default.
    pub fn with_defaults() -> Self {
        let defs: BTreeMap<&'static str, SettingDef> = schema()
            .into_iter()
            .map(|definition| (definition.key, definition))
            .collect();
        let values = defs
            .values()
            .map(|definition| (definition.key, definition.default.clone()))
            .collect();
        Self { defs, values }
    }

    /// Parses settings text; keys that are absent keep their defaults.
    pub fn parse(text: &str) -> Result<Self, SettingsError> {
        let document = config::parse(text)?;
        let mut settings = Self::with_defaults();
        for (section, table) in document.sections() {
            for (key, value) in table {
                let full_key = if section.is_empty() {
                    key.clone()
                } else {
                    format!("{section}.{key}")
                };
                let converted = match value {
                    Value::Bool(flag) => SettingValue::Bool(*flag),
                    Value::Integer(number) => SettingValue::Int(*number),
                    Value::String(string) => SettingValue::Text(string.clone()),
                    Value::Array(_) => {
                        return Err(SettingsError::TypeMismatch {
                            key: full_key,
                            expected: "a single value",
                        })
                    }
                };
                settings.set(&full_key, converted)?;
            }
        }
        Ok(settings)
    }

    /// Reads and parses a settings file. A missing file yields the defaults.
    pub fn load_file(path: impl AsRef<Path>) -> Result<Self, SettingsError> {
        let path = path.as_ref();
        match fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::with_defaults()),
            Err(source) => Err(SettingsError::Io {
                path: path.to_path_buf(),
                source,
            }),
        }
    }

    /// Writes the settings atomically (temporary file, then rename).
    pub fn save_file(&self, path: impl AsRef<Path>) -> Result<(), SettingsError> {
        let path = path.as_ref();
        let io_error = |source: io::Error| SettingsError::Io {
            path: path.to_path_buf(),
            source,
        };
        let mut temporary = path.as_os_str().to_owned();
        temporary.push(".tmp");
        let temporary = PathBuf::from(temporary);
        fs::write(&temporary, self.render()).map_err(io_error)?;
        fs::rename(&temporary, path).map_err(io_error)
    }

    /// Renders text that [`Settings::parse`] reads back identically.
    pub fn render(&self) -> String {
        let mut document = Document::new();
        for (key, value) in &self.values {
            // Every schema key has the form `section.key`.
            if let Some((section, name)) = key.split_once('.') {
                let converted = match value {
                    SettingValue::Bool(flag) => Value::Bool(*flag),
                    SettingValue::Int(number) => Value::Integer(*number),
                    SettingValue::Text(string) => Value::String(string.clone()),
                };
                document.set(section, name, converted);
            }
        }
        document.render()
    }

    /// The declaration of a setting.
    pub fn definition(&self, key: &str) -> Option<&SettingDef> {
        self.defs.get(key)
    }

    /// The allowed range of an integer setting.
    pub fn range(&self, key: &str) -> Option<(i64, i64)> {
        match self.defs.get(key)?.kind {
            Kind::Int { min, max } => Some((min, max)),
            _ => None,
        }
    }

    /// Current value of a setting.
    pub fn get(&self, key: &str) -> Option<&SettingValue> {
        self.values.get(key)
    }

    /// Current value of a boolean setting.
    pub fn get_bool(&self, key: &str) -> Option<bool> {
        match self.get(key)? {
            SettingValue::Bool(flag) => Some(*flag),
            _ => None,
        }
    }

    /// Current value of an integer setting.
    pub fn get_int(&self, key: &str) -> Option<i64> {
        match self.get(key)? {
            SettingValue::Int(number) => Some(*number),
            _ => None,
        }
    }

    /// Current value of a text or choice setting.
    pub fn get_text(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            SettingValue::Text(string) => Some(string),
            _ => None,
        }
    }

    /// Iterates over all settings in key order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &SettingValue)> {
        self.values.iter().map(|(key, value)| (*key, value))
    }

    /// Sets a value after validating it against the schema.
    pub fn set(&mut self, key: &str, value: SettingValue) -> Result<(), SettingsError> {
        let definition = self
            .defs
            .get(key)
            .ok_or_else(|| SettingsError::UnknownKey(key.to_string()))?;
        validate(definition, &value)?;
        let key = definition.key;
        self.values.insert(key, value);
        Ok(())
    }

    /// Sets a value from text, for example from a command line. Booleans
    /// accept `true`/`false`/`on`/`off`.
    pub fn set_from_text(&mut self, key: &str, input: &str) -> Result<(), SettingsError> {
        let definition = self
            .defs
            .get(key)
            .ok_or_else(|| SettingsError::UnknownKey(key.to_string()))?;
        let invalid = || SettingsError::InvalidInput {
            key: key.to_string(),
            text: input.to_string(),
        };
        let value = match definition.kind {
            Kind::Bool => match input.trim() {
                "true" | "on" => SettingValue::Bool(true),
                "false" | "off" => SettingValue::Bool(false),
                _ => return Err(invalid()),
            },
            Kind::Int { .. } => SettingValue::Int(input.trim().parse().map_err(|_| invalid())?),
            Kind::Choice(_) | Kind::Text { .. } => SettingValue::Text(input.to_string()),
        };
        self.set(key, value)
    }

    /// Flips a boolean setting and returns the new value.
    pub fn toggle(&mut self, key: &str) -> Result<bool, SettingsError> {
        let current = match self.defs.get(key) {
            None => return Err(SettingsError::UnknownKey(key.to_string())),
            Some(definition) if definition.kind != Kind::Bool => {
                return Err(SettingsError::TypeMismatch {
                    key: key.to_string(),
                    expected: "a boolean",
                })
            }
            Some(_) => self.get_bool(key).unwrap_or(false),
        };
        self.set(key, SettingValue::Bool(!current))?;
        Ok(!current)
    }

    /// Restores one setting to its default.
    pub fn reset(&mut self, key: &str) -> Result<(), SettingsError> {
        let default = self
            .defs
            .get(key)
            .ok_or_else(|| SettingsError::UnknownKey(key.to_string()))?
            .default
            .clone();
        self.set(key, default)
    }
}

fn validate(definition: &SettingDef, value: &SettingValue) -> Result<(), SettingsError> {
    let key = definition.key.to_string();
    match (&definition.kind, value) {
        (Kind::Bool, SettingValue::Bool(_)) => Ok(()),
        (Kind::Int { min, max }, SettingValue::Int(number)) => {
            if (*min..=*max).contains(number) {
                Ok(())
            } else {
                Err(SettingsError::OutOfRange {
                    key,
                    min: *min,
                    max: *max,
                    value: *number,
                })
            }
        }
        (Kind::Choice(options), SettingValue::Text(choice)) => {
            if options.contains(&choice.as_str()) {
                Ok(())
            } else {
                Err(SettingsError::InvalidChoice {
                    key,
                    value: choice.clone(),
                    options: options.join(", "),
                })
            }
        }
        (Kind::Text { max_len }, SettingValue::Text(string)) => {
            if string.len() <= *max_len {
                Ok(())
            } else {
                Err(SettingsError::TooLong {
                    key,
                    max_len: *max_len,
                })
            }
        }
        (kind, _) => Err(SettingsError::TypeMismatch {
            key,
            expected: match kind {
                Kind::Bool => "a boolean",
                Kind::Int { .. } => "an integer",
                Kind::Choice(_) => "one of the listed choices",
                Kind::Text { .. } => "text",
            },
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_testutil::TempDir;

    #[test]
    fn defaults_satisfy_their_own_schema() {
        let settings = Settings::with_defaults();
        for definition in schema() {
            validate(&definition, &definition.default).expect("default is valid");
            assert_eq!(settings.get(definition.key), Some(&definition.default));
        }
        assert_eq!(settings.get_text("appearance.mode"), Some("auto"));
        assert_eq!(settings.get_int("dock.size"), Some(56));
        assert_eq!(settings.get_bool("dock.enabled"), Some(true));
    }

    #[test]
    fn schema_keys_are_unique_and_sectioned() {
        let mut keys: Vec<&str> = schema().iter().map(|definition| definition.key).collect();
        assert!(keys.iter().all(|key| key.split_once('.').is_some()));
        keys.sort_unstable();
        let before = keys.len();
        keys.dedup();
        assert_eq!(before, keys.len());
    }

    #[test]
    fn validates_values() {
        let mut settings = Settings::with_defaults();
        settings
            .set("dock.size", SettingValue::Int(80))
            .expect("in range");
        assert!(matches!(
            settings.set("dock.size", SettingValue::Int(500)),
            Err(SettingsError::OutOfRange {
                min: 32,
                max: 128,
                value: 500,
                ..
            })
        ));
        assert!(matches!(
            settings.set("appearance.mode", SettingValue::Text("sepia".into())),
            Err(SettingsError::InvalidChoice { .. })
        ));
        assert!(matches!(
            settings.set("dock.enabled", SettingValue::Int(1)),
            Err(SettingsError::TypeMismatch { .. })
        ));
        assert!(matches!(
            settings.set("appearance.theme", SettingValue::Text("x".repeat(65))),
            Err(SettingsError::TooLong { .. })
        ));
        assert!(matches!(
            settings.set("nothing.here", SettingValue::Bool(true)),
            Err(SettingsError::UnknownKey(_))
        ));
        assert_eq!(
            settings.get_int("dock.size"),
            Some(80),
            "failed sets change nothing"
        );
    }

    #[test]
    fn sets_values_from_text() {
        let mut settings = Settings::with_defaults();
        settings
            .set_from_text("dock.auto_hide", "on")
            .expect("bool");
        settings.set_from_text("quick.volume", " 35 ").expect("int");
        settings
            .set_from_text("taskbar.position", "top")
            .expect("choice");
        assert_eq!(settings.get_bool("dock.auto_hide"), Some(true));
        assert_eq!(settings.get_int("quick.volume"), Some(35));
        assert_eq!(settings.get_text("taskbar.position"), Some("top"));
        assert!(matches!(
            settings.set_from_text("dock.auto_hide", "maybe"),
            Err(SettingsError::InvalidInput { .. })
        ));
        assert!(matches!(
            settings.set_from_text("quick.volume", "loud"),
            Err(SettingsError::InvalidInput { .. })
        ));
    }

    #[test]
    fn toggles_and_resets() {
        let mut settings = Settings::with_defaults();
        assert!(settings.toggle("quick.bluetooth").expect("toggle"));
        assert!(!settings.toggle("quick.bluetooth").expect("toggle"));
        assert!(matches!(
            settings.toggle("dock.size"),
            Err(SettingsError::TypeMismatch { .. })
        ));
        assert!(matches!(
            settings.toggle("ghost.key"),
            Err(SettingsError::UnknownKey(_))
        ));

        settings
            .set("quick.volume", SettingValue::Int(10))
            .expect("set");
        settings.reset("quick.volume").expect("reset");
        assert_eq!(settings.get_int("quick.volume"), Some(50));
        assert_eq!(settings.range("quick.volume"), Some((0, 100)));
        assert_eq!(settings.range("dock.enabled"), None);
    }

    #[test]
    fn parses_partial_files_and_rejects_bad_ones() {
        let settings = Settings::parse("[dock]\nsize = 72\nauto_hide = true\n").expect("parses");
        assert_eq!(settings.get_int("dock.size"), Some(72));
        assert_eq!(settings.get_bool("dock.auto_hide"), Some(true));
        assert_eq!(
            settings.get_int("taskbar.height"),
            Some(48),
            "unset keys keep defaults"
        );

        assert!(matches!(
            Settings::parse("[dock]\nsize = 9999\n"),
            Err(SettingsError::OutOfRange { .. })
        ));
        assert!(matches!(
            Settings::parse("[dock]\nunknown = 1\n"),
            Err(SettingsError::UnknownKey(_))
        ));
        assert!(matches!(
            Settings::parse("[dock]\nsize = [1, 2]\n"),
            Err(SettingsError::TypeMismatch { .. })
        ));
        assert!(matches!(
            Settings::parse("garbage"),
            Err(SettingsError::Config(_))
        ));
    }

    #[test]
    fn render_round_trips() {
        let mut settings = Settings::with_defaults();
        settings
            .set("dock.size", SettingValue::Int(100))
            .expect("set");
        settings
            .set(
                "appearance.theme",
                SettingValue::Text("my \"quoted\" theme".into()),
            )
            .expect("set");
        assert_eq!(
            Settings::parse(&settings.render()).expect("reparses"),
            settings
        );
    }

    #[test]
    fn saves_and_loads_files() {
        let dir = TempDir::new("rustnt-settings").expect("temp dir");
        let path = dir.path().join("settings.toml");

        assert_eq!(
            Settings::load_file(&path).expect("missing file gives defaults"),
            Settings::with_defaults()
        );

        let mut settings = Settings::with_defaults();
        settings
            .set("quick.volume", SettingValue::Int(7))
            .expect("set");
        settings.save_file(&path).expect("save");
        assert_eq!(Settings::load_file(&path).expect("load"), settings);
        assert!(!dir.path().join("settings.toml.tmp").exists());
    }
}
