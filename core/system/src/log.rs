//! A tiny leveled logger that writes to standard error.
//!
//! Use the exported macros: [`log_error!`], [`log_warn!`], [`log_info!`] and
//! [`log_debug!`]. The maximum level defaults to `info` and can be set with
//! [`set_max_level`] or the `RUSTNT_LOG` environment variable.

use std::fmt;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Severity of a log record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Something failed.
    Error = 1,
    /// Something unexpected but recoverable.
    Warn = 2,
    /// Normal operation milestones.
    Info = 3,
    /// Detailed diagnostics.
    Debug = 4,
}

impl Level {
    /// Parses `error`, `warn`, `info` or `debug` (case-insensitive).
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "error" => Some(Self::Error),
            "warn" => Some(Self::Warn),
            "info" => Some(Self::Info),
            "debug" => Some(Self::Debug),
            _ => None,
        }
    }

    /// Upper-case label used in output.
    pub fn label(self) -> &'static str {
        match self {
            Self::Error => "ERROR",
            Self::Warn => "WARN",
            Self::Info => "INFO",
            Self::Debug => "DEBUG",
        }
    }
}

static MAX_LEVEL: AtomicU8 = AtomicU8::new(Level::Info as u8);

/// Sets the most verbose level that will be written.
pub fn set_max_level(level: Level) {
    MAX_LEVEL.store(level as u8, Ordering::Relaxed);
}

/// Returns true if records of `level` are currently written.
pub fn enabled(level: Level) -> bool {
    (level as u8) <= MAX_LEVEL.load(Ordering::Relaxed)
}

/// Reads `RUSTNT_LOG` and applies it. Returns the level that was set, if any.
pub fn init_from_env() -> Option<Level> {
    let level = std::env::var("RUSTNT_LOG")
        .ok()
        .and_then(|value| Level::parse(&value))?;
    set_max_level(level);
    Some(level)
}

/// Writes one record. Prefer the macros.
pub fn write_record(level: Level, target: &str, args: fmt::Arguments<'_>) {
    if !enabled(level) {
        return;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    eprintln!(
        "[{}.{:03}] {:<5} {}: {}",
        now.as_secs(),
        now.subsec_millis(),
        level.label(),
        target,
        args
    );
}

/// Logs at error level.
#[macro_export]
macro_rules! log_error {
    ($($arg:tt)*) => {
        $crate::log::write_record($crate::log::Level::Error, module_path!(), format_args!($($arg)*))
    };
}

/// Logs at warn level.
#[macro_export]
macro_rules! log_warn {
    ($($arg:tt)*) => {
        $crate::log::write_record($crate::log::Level::Warn, module_path!(), format_args!($($arg)*))
    };
}

/// Logs at info level.
#[macro_export]
macro_rules! log_info {
    ($($arg:tt)*) => {
        $crate::log::write_record($crate::log::Level::Info, module_path!(), format_args!($($arg)*))
    };
}

/// Logs at debug level.
#[macro_export]
macro_rules! log_debug {
    ($($arg:tt)*) => {
        $crate::log::write_record($crate::log::Level::Debug, module_path!(), format_args!($($arg)*))
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_levels() {
        assert_eq!(Level::parse("DEBUG"), Some(Level::Debug));
        assert_eq!(Level::parse(" warn "), Some(Level::Warn));
        assert_eq!(Level::parse("loud"), None);
    }

    #[test]
    fn level_filtering_follows_the_maximum() {
        set_max_level(Level::Warn);
        assert!(enabled(Level::Error));
        assert!(enabled(Level::Warn));
        assert!(!enabled(Level::Info));
        assert!(!enabled(Level::Debug));
        set_max_level(Level::Info);
        assert!(enabled(Level::Info));
        // Exercise the macros; output goes to stderr and is not asserted on.
        crate::log_info!("test record {}", 1);
        crate::log_debug!("hidden record");
    }
}
