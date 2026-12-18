//! Colors, themes and light/dark mode handling.
//!
//! A theme is a small configuration file (see `themes/ayanami-light.toml`).
//! Every theme is validated on load: colors must be valid hex values, metrics
//! must be in range, and the main text colors must be readable on their
//! backgrounds (WCAG contrast ratio of at least 4.5 for body text and 3.0 for
//! muted text). A theme that fails validation is rejected, never silently
//! patched.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rustnt_config::{self as config, Document, Value};

/// The built-in light theme file.
pub const BUILTIN_LIGHT: &str = include_str!("../../../themes/ayanami-light.toml");
/// The built-in dark theme file.
pub const BUILTIN_DARK: &str = include_str!("../../../themes/ayanami-dark.toml");

/// Minimum contrast for body text (WCAG AA).
pub const MIN_TEXT_CONTRAST: f64 = 4.5;
/// Minimum contrast for muted text.
pub const MIN_MUTED_CONTRAST: f64 = 3.0;

/// Errors produced by this crate.
#[derive(Debug)]
pub enum ThemeError {
    /// A color is not `#rrggbb` or `#rrggbbaa`.
    InvalidColor(String),
    /// A required key is missing.
    MissingKey {
        /// Section name.
        section: &'static str,
        /// Key name.
        key: &'static str,
    },
    /// A value is not acceptable.
    InvalidValue {
        /// Dotted key.
        key: String,
        /// Why it was rejected.
        reason: String,
    },
    /// The text is not valid configuration syntax.
    Config(config::ParseError),
    /// Two colors are too close to be readable together.
    LowContrast {
        /// The color pair, for example `text on background`.
        pair: &'static str,
        /// The measured ratio.
        ratio: f64,
        /// The required minimum.
        minimum: f64,
    },
    /// No theme has this name.
    UnknownTheme(String),
    /// A theme with this name already exists.
    DuplicateTheme(String),
    /// No theme of the opposite mode is available.
    NoCounterpart(String),
    /// Reading a file failed.
    Io {
        /// Path involved.
        path: PathBuf,
        /// Underlying error.
        source: io::Error,
    },
}

impl fmt::Display for ThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidColor(text) => {
                write!(f, "invalid color '{text}': expected #rrggbb or #rrggbbaa")
            }
            Self::MissingKey { section, key } => {
                write!(f, "theme is missing '{key}' in [{section}]")
            }
            Self::InvalidValue { key, reason } => {
                write!(f, "invalid theme value '{key}': {reason}")
            }
            Self::Config(error) => write!(f, "{error}"),
            Self::LowContrast {
                pair,
                ratio,
                minimum,
            } => write!(
                f,
                "contrast of {pair} is {ratio:.2}:1 but at least {minimum:.1}:1 is required"
            ),
            Self::UnknownTheme(name) => write!(f, "unknown theme '{name}'"),
            Self::DuplicateTheme(name) => write!(f, "theme '{name}' already exists"),
            Self::NoCounterpart(name) => {
                write!(
                    f,
                    "theme '{name}' has no theme of the opposite mode to switch to"
                )
            }
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
        }
    }
}

impl std::error::Error for ThemeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Config(error) => Some(error),
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl From<config::ParseError> for ThemeError {
    fn from(error: config::ParseError) -> Self {
        Self::Config(error)
    }
}

/// An RGBA color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    /// Red channel.
    pub r: u8,
    /// Green channel.
    pub g: u8,
    /// Blue channel.
    pub b: u8,
    /// Alpha channel; 255 is opaque.
    pub a: u8,
}

impl Color {
    /// An opaque color.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// A color with alpha.
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Parses `#rrggbb` or `#rrggbbaa`.
    pub fn parse_hex(text: &str) -> Result<Self, ThemeError> {
        let invalid = || ThemeError::InvalidColor(text.to_string());
        let digits = text.strip_prefix('#').ok_or_else(invalid)?;
        let valid = (digits.len() == 6 || digits.len() == 8)
            && digits.bytes().all(|byte| byte.is_ascii_hexdigit());
        if !valid {
            return Err(invalid());
        }
        let channel = |index: usize| u8::from_str_radix(&digits[index..index + 2], 16);
        let parse = || -> Result<Color, std::num::ParseIntError> {
            Ok(Color {
                r: channel(0)?,
                g: channel(2)?,
                b: channel(4)?,
                a: if digits.len() == 8 { channel(6)? } else { 255 },
            })
        };
        parse().map_err(|_| invalid())
    }

    /// Renders `#rrggbb`, or `#rrggbbaa` when not opaque.
    pub fn to_hex(&self) -> String {
        if self.a == 255 {
            format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            format!("#{:02x}{:02x}{:02x}{:02x}", self.r, self.g, self.b, self.a)
        }
    }

    /// Returns this color composited over an opaque background.
    pub fn over(&self, background: &Color) -> Color {
        let alpha = u32::from(self.a);
        let mix = |front: u8, back: u8| {
            ((u32::from(front) * alpha + u32::from(back) * (255 - alpha) + 127) / 255) as u8
        };
        Color::rgb(
            mix(self.r, background.r),
            mix(self.g, background.g),
            mix(self.b, background.b),
        )
    }

    /// WCAG relative luminance in `0.0..=1.0`.
    pub fn luminance(&self) -> f64 {
        fn linear(channel: u8) -> f64 {
            let value = f64::from(channel) / 255.0;
            if value <= 0.03928 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }

    /// WCAG contrast ratio between two colors, in `1.0..=21.0`.
    pub fn contrast_ratio(&self, other: &Color) -> f64 {
        let (first, second) = (self.luminance(), other.luminance());
        let (lighter, darker) = if first >= second {
            (first, second)
        } else {
            (second, first)
        };
        (lighter + 0.05) / (darker + 0.05)
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

/// Whether a theme is light or dark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Dark text on a light background.
    Light,
    /// Light text on a dark background.
    Dark,
}

impl Mode {
    /// The name used in theme files.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    /// The opposite mode.
    pub fn opposite(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        }
    }

    fn parse(text: &str) -> Result<Self, ThemeError> {
        match text {
            "light" => Ok(Self::Light),
            "dark" => Ok(Self::Dark),
            other => Err(invalid(
                "theme.mode",
                format!("'{other}' is not 'light' or 'dark'"),
            )),
        }
    }
}

/// A complete visual theme.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    /// Unique lowercase name.
    pub name: String,
    /// Light or dark.
    pub mode: Mode,
    /// Name of the theme to switch to when toggling the mode.
    pub counterpart: Option<String>,
    /// Highlight color for selection and focus.
    pub accent: Color,
    /// Desktop and window background.
    pub background: Color,
    /// Surfaces such as panels, menus and cards.
    pub surface: Color,
    /// Hovered or secondary surfaces.
    pub surface_alt: Color,
    /// Body text.
    pub text: Color,
    /// Secondary text.
    pub text_muted: Color,
    /// Borders and separators.
    pub border: Color,
    /// Errors and destructive actions.
    pub danger: Color,
    /// Success states.
    pub success: Color,
    /// Warnings.
    pub warning: Color,
    /// Corner radius in pixels, `0..=32`.
    pub corner_radius: u32,
    /// Font size in points, `8..=32`.
    pub font_size: u32,
    /// Animation duration in milliseconds, `0..=1000`; `0` disables animation.
    pub animation_ms: u32,
    /// CSS-style font family list.
    pub font_family: String,
}

impl Theme {
    /// Parses and validates theme text.
    pub fn parse(text: &str) -> Result<Self, ThemeError> {
        let document = config::parse(text)?;

        let name = required_str(&document, "theme", "name")?;
        validate_name(&name)?;
        let mode = Mode::parse(&required_str(&document, "theme", "mode")?)?;
        let counterpart = match document.get_str("theme", "counterpart") {
            Some(other) => {
                validate_name(other)?;
                Some(other.to_string())
            }
            None => None,
        };

        let color = |key: &'static str| -> Result<Color, ThemeError> {
            Color::parse_hex(&required_str(&document, "colors", key)?)
        };
        let theme = Self {
            name,
            mode,
            counterpart,
            accent: color("accent")?,
            background: color("background")?,
            surface: color("surface")?,
            surface_alt: color("surface_alt")?,
            text: color("text")?,
            text_muted: color("text_muted")?,
            border: color("border")?,
            danger: color("danger")?,
            success: color("success")?,
            warning: color("warning")?,
            corner_radius: metric(&document, "corner_radius", 8, 0, 32)?,
            font_size: metric(&document, "font_size", 11, 8, 32)?,
            animation_ms: metric(&document, "animation_ms", 180, 0, 1000)?,
            font_family: document
                .get_str("fonts", "family")
                .unwrap_or("Inter, Noto Sans, sans-serif")
                .to_string(),
        };
        theme.check_contrast()?;
        Ok(theme)
    }

    /// Checks that text is readable on the backgrounds it is drawn on.
    pub fn check_contrast(&self) -> Result<(), ThemeError> {
        let checks = [
            (
                "text on background",
                &self.text,
                &self.background,
                MIN_TEXT_CONTRAST,
            ),
            (
                "text on surface",
                &self.text,
                &self.surface,
                MIN_TEXT_CONTRAST,
            ),
            (
                "muted text on background",
                &self.text_muted,
                &self.background,
                MIN_MUTED_CONTRAST,
            ),
        ];
        for (pair, foreground, background, minimum) in checks {
            let backdrop = background.over(&Color::rgb(0, 0, 0));
            let ratio = foreground.over(&backdrop).contrast_ratio(&backdrop);
            if ratio < minimum {
                return Err(ThemeError::LowContrast {
                    pair,
                    ratio,
                    minimum,
                });
            }
        }
        Ok(())
    }

    /// Renders text that [`Theme::parse`] reads back identically.
    pub fn render(&self) -> String {
        let mut document = Document::new();
        document.set("theme", "name", Value::String(self.name.clone()));
        document.set(
            "theme",
            "mode",
            Value::String(self.mode.as_str().to_string()),
        );
        if let Some(counterpart) = &self.counterpart {
            document.set("theme", "counterpart", Value::String(counterpart.clone()));
        }
        let colors = [
            ("accent", &self.accent),
            ("background", &self.background),
            ("surface", &self.surface),
            ("surface_alt", &self.surface_alt),
            ("text", &self.text),
            ("text_muted", &self.text_muted),
            ("border", &self.border),
            ("danger", &self.danger),
            ("success", &self.success),
            ("warning", &self.warning),
        ];
        for (key, value) in colors {
            document.set("colors", key, Value::String(value.to_hex()));
        }
        document.set(
            "metrics",
            "corner_radius",
            Value::Integer(i64::from(self.corner_radius)),
        );
        document.set(
            "metrics",
            "font_size",
            Value::Integer(i64::from(self.font_size)),
        );
        document.set(
            "metrics",
            "animation_ms",
            Value::Integer(i64::from(self.animation_ms)),
        );
        document.set("fonts", "family", Value::String(self.font_family.clone()));
        document.render()
    }
}

fn invalid(key: &str, reason: String) -> ThemeError {
    ThemeError::InvalidValue {
        key: key.to_string(),
        reason,
    }
}

fn validate_name(name: &str) -> Result<(), ThemeError> {
    let valid = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '-' | '_'));
    if valid {
        Ok(())
    } else {
        Err(invalid(
            "theme.name",
            format!("'{name}' must be 1-64 lowercase letters, digits, '-' or '_'"),
        ))
    }
}

fn required_str(
    document: &Document,
    section: &'static str,
    key: &'static str,
) -> Result<String, ThemeError> {
    match document.get_str(section, key) {
        Some(value) if !value.trim().is_empty() => Ok(value.to_string()),
        _ => Err(ThemeError::MissingKey { section, key }),
    }
}

fn metric(
    document: &Document,
    key: &str,
    default: u32,
    min: u32,
    max: u32,
) -> Result<u32, ThemeError> {
    let Some(value) = document.get("metrics", key) else {
        return Ok(default);
    };
    let number = value
        .as_integer()
        .ok_or_else(|| invalid(&format!("metrics.{key}"), "must be an integer".to_string()))?;
    u32::try_from(number)
        .ok()
        .filter(|number| (min..=max).contains(number))
        .ok_or_else(|| {
            invalid(
                &format!("metrics.{key}"),
                format!("{number} is outside {min}..={max}"),
            )
        })
}

/// A set of available themes and the active one.
#[derive(Debug, Clone)]
pub struct ThemeManager {
    themes: BTreeMap<String, Theme>,
    builtin: Vec<String>,
    active: String,
}

impl ThemeManager {
    /// Creates a manager with the built-in light and dark themes; the light
    /// theme is active.
    pub fn new() -> Result<Self, ThemeError> {
        let light = Theme::parse(BUILTIN_LIGHT)?;
        let dark = Theme::parse(BUILTIN_DARK)?;
        let active = light.name.clone();
        let builtin = vec![light.name.clone(), dark.name.clone()];
        let themes = BTreeMap::from([(light.name.clone(), light), (dark.name.clone(), dark)]);
        Ok(Self {
            themes,
            builtin,
            active,
        })
    }

    /// Adds a custom theme. Built-in names and existing names are rejected.
    pub fn add(&mut self, theme: Theme) -> Result<(), ThemeError> {
        if self.themes.contains_key(&theme.name) {
            return Err(ThemeError::DuplicateTheme(theme.name));
        }
        self.themes.insert(theme.name.clone(), theme);
        Ok(())
    }

    /// Loads every `*.toml` file of a directory as a custom theme and returns
    /// how many were added. Fails on the first invalid file.
    pub fn load_dir(&mut self, dir: impl AsRef<Path>) -> Result<usize, ThemeError> {
        let dir = dir.as_ref();
        let io_error = |path: &Path, source: io::Error| ThemeError::Io {
            path: path.to_path_buf(),
            source,
        };
        let entries = fs::read_dir(dir).map_err(|source| io_error(dir, source))?;
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "toml")
            })
            .collect();
        paths.sort();

        let mut added = 0;
        for path in paths {
            let text = fs::read_to_string(&path).map_err(|source| io_error(&path, source))?;
            self.add(Theme::parse(&text)?)?;
            added += 1;
        }
        Ok(added)
    }

    /// Theme names in alphabetical order.
    pub fn names(&self) -> Vec<&str> {
        self.themes.keys().map(String::as_str).collect()
    }

    /// Returns true for the themes that ship with the OS.
    pub fn is_builtin(&self, name: &str) -> bool {
        self.builtin.iter().any(|builtin| builtin == name)
    }

    /// Looks up a theme.
    pub fn get(&self, name: &str) -> Option<&Theme> {
        self.themes.get(name)
    }

    /// The active theme.
    pub fn active(&self) -> &Theme {
        // `active` is only ever set to names that exist in `themes`.
        &self.themes[&self.active]
    }

    /// Activates a theme by name.
    pub fn set_active(&mut self, name: &str) -> Result<(), ThemeError> {
        if !self.themes.contains_key(name) {
            return Err(ThemeError::UnknownTheme(name.to_string()));
        }
        self.active = name.to_string();
        Ok(())
    }

    /// Switches to the counterpart of the active theme; when it names none,
    /// to the first theme of the opposite mode. Returns the new active name.
    pub fn toggle_mode(&mut self) -> Result<&str, ThemeError> {
        let current = self.active();
        let wanted = current.mode.opposite();
        let target = current
            .counterpart
            .as_ref()
            .filter(|name| {
                self.themes
                    .get(*name)
                    .is_some_and(|theme| theme.mode == wanted)
            })
            .cloned()
            .or_else(|| {
                self.themes
                    .values()
                    .find(|theme| theme.mode == wanted)
                    .map(|theme| theme.name.clone())
            })
            .ok_or_else(|| ThemeError::NoCounterpart(current.name.clone()))?;
        self.active = target;
        Ok(&self.active)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_testutil::TempDir;

    #[test]
    fn parses_and_formats_colors() {
        assert_eq!(
            Color::parse_hex("#2f6fd6").expect("parses"),
            Color::rgb(0x2f, 0x6f, 0xd6)
        );
        assert_eq!(
            Color::parse_hex("#00000080").expect("parses"),
            Color::rgba(0, 0, 0, 0x80)
        );
        assert_eq!(Color::rgb(255, 0, 16).to_hex(), "#ff0010");
        assert_eq!(Color::rgba(1, 2, 3, 4).to_hex(), "#01020304");
        for bad in ["2f6fd6", "#fff", "#gggggg", "#12345", "#1234567", ""] {
            assert!(Color::parse_hex(bad).is_err(), "'{bad}' should be rejected");
        }
    }

    #[test]
    fn contrast_matches_known_values() {
        let black = Color::rgb(0, 0, 0);
        let white = Color::rgb(255, 255, 255);
        assert!((black.contrast_ratio(&white) - 21.0).abs() < 1e-9);
        assert!((white.contrast_ratio(&white) - 1.0).abs() < 1e-9);
        // #777777 on white is the classic 4.48:1 example.
        let grey = Color::rgb(0x77, 0x77, 0x77);
        assert!((grey.contrast_ratio(&white) - 4.48).abs() < 0.01);
    }

    #[test]
    fn alpha_compositing() {
        let background = Color::rgb(255, 255, 255);
        assert_eq!(
            Color::rgba(0, 0, 0, 255).over(&background),
            Color::rgb(0, 0, 0)
        );
        assert_eq!(Color::rgba(0, 0, 0, 0).over(&background), background);
        assert_eq!(
            Color::rgba(0, 0, 0, 128).over(&background),
            Color::rgb(127, 127, 127)
        );
    }

    #[test]
    fn builtin_themes_are_valid() {
        let light = Theme::parse(BUILTIN_LIGHT).expect("light parses");
        let dark = Theme::parse(BUILTIN_DARK).expect("dark parses");
        assert_eq!(light.mode, Mode::Light);
        assert_eq!(dark.mode, Mode::Dark);
        assert_eq!(light.counterpart.as_deref(), Some("ayanami-dark"));
        assert!(light.background.luminance() > dark.background.luminance());
    }

    #[test]
    fn render_round_trips() {
        let theme = Theme::parse(BUILTIN_DARK).expect("parses");
        assert_eq!(Theme::parse(&theme.render()).expect("reparses"), theme);
    }

    #[test]
    fn rejects_unreadable_themes() {
        let text = BUILTIN_LIGHT.replace("text = \"#1a1c28\"", "text = \"#e0e0e0\"");
        match Theme::parse(&text) {
            Err(ThemeError::LowContrast { pair, .. }) => assert_eq!(pair, "text on background"),
            other => panic!("expected LowContrast, got {other:?}"),
        }
    }

    #[test]
    fn rejects_invalid_values() {
        let bad_radius = BUILTIN_LIGHT.replace("corner_radius = 10", "corner_radius = 99");
        assert!(matches!(
            Theme::parse(&bad_radius),
            Err(ThemeError::InvalidValue { .. })
        ));
        let bad_mode = BUILTIN_LIGHT.replace("mode = \"light\"", "mode = \"sepia\"");
        assert!(matches!(
            Theme::parse(&bad_mode),
            Err(ThemeError::InvalidValue { .. })
        ));
        let bad_name = BUILTIN_LIGHT.replace("name = \"ayanami-light\"", "name = \"Bad Name\"");
        assert!(matches!(
            Theme::parse(&bad_name),
            Err(ThemeError::InvalidValue { .. })
        ));
        let bad_color = BUILTIN_LIGHT.replace("#2f6fd6", "blue");
        assert!(matches!(
            Theme::parse(&bad_color),
            Err(ThemeError::InvalidColor(_))
        ));
        let missing = BUILTIN_LIGHT.replace("border = \"#cfd5e4\"\n", "");
        assert!(matches!(
            Theme::parse(&missing),
            Err(ThemeError::MissingKey { key: "border", .. })
        ));
        assert!(matches!(
            Theme::parse("nonsense"),
            Err(ThemeError::Config(_))
        ));
    }

    #[test]
    fn manager_switches_between_light_and_dark() {
        let mut manager = ThemeManager::new().expect("manager");
        assert_eq!(manager.active().name, "ayanami-light");
        assert_eq!(manager.toggle_mode().expect("toggle"), "ayanami-dark");
        assert_eq!(manager.active().mode, Mode::Dark);
        assert_eq!(manager.toggle_mode().expect("toggle"), "ayanami-light");
        assert!(manager.is_builtin("ayanami-dark"));
        assert!(matches!(
            manager.set_active("ghost"),
            Err(ThemeError::UnknownTheme(_))
        ));
    }

    #[test]
    fn custom_themes_can_be_added_and_toggled() {
        let mut manager = ThemeManager::new().expect("manager");
        let custom_text = BUILTIN_DARK
            .replace("ayanami-dark", "midnight")
            .replace("#6cb4ff", "#ff79c6");
        let custom = Theme::parse(&custom_text).expect("custom parses");
        assert!(!manager.is_builtin("midnight"));
        manager.add(custom.clone()).expect("added");
        assert!(matches!(
            manager.add(custom),
            Err(ThemeError::DuplicateTheme(_))
        ));
        assert_eq!(
            manager.names(),
            vec!["ayanami-dark", "ayanami-light", "midnight"]
        );

        manager.set_active("midnight").expect("activate");
        assert_eq!(manager.toggle_mode().expect("toggle"), "ayanami-light");
    }

    #[test]
    fn loads_themes_from_a_directory() {
        let dir = TempDir::new("rustnt-themes").expect("temp dir");
        let text = BUILTIN_LIGHT
            .replace("ayanami-light", "paper")
            .replace("counterpart = \"ayanami-dark\"\n", "");
        dir.write("paper.toml", &text).expect("write theme");
        dir.write("readme.txt", "ignored").expect("write other");

        let mut manager = ThemeManager::new().expect("manager");
        assert_eq!(manager.load_dir(dir.path()).expect("loads"), 1);
        assert!(manager.get("paper").is_some());

        dir.write("broken.toml", "[theme]\nname = \"broken\"\n")
            .expect("write broken");
        assert!(manager.load_dir(dir.path()).is_err());
    }
}
