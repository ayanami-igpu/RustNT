//! Memory statistics (`/proc/meminfo`) and pressure classification.

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

/// Errors produced by this crate.
#[derive(Debug)]
pub enum MemoryError {
    /// Reading the statistics file failed.
    Io(io::Error),
    /// A required field is absent.
    MissingField(&'static str),
    /// A field value is not a number.
    InvalidNumber {
        /// Field name.
        field: String,
        /// Offending text.
        value: String,
    },
    /// Pressure thresholds are not `0 < elevated < critical <= 1`.
    InvalidPolicy(&'static str),
}

impl fmt::Display for MemoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "cannot read memory statistics: {error}"),
            Self::MissingField(field) => write!(f, "meminfo is missing field '{field}'"),
            Self::InvalidNumber { field, value } => {
                write!(f, "meminfo field '{field}' has invalid number '{value}'")
            }
            Self::InvalidPolicy(reason) => write!(f, "invalid pressure policy: {reason}"),
        }
    }
}

impl std::error::Error for MemoryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for MemoryError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// A snapshot of system memory, all values in bytes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MemInfo {
    /// Total usable RAM.
    pub total_bytes: u64,
    /// Completely unused RAM.
    pub free_bytes: u64,
    /// Estimate of RAM available to start new applications.
    pub available_bytes: u64,
    /// Buffer cache.
    pub buffers_bytes: u64,
    /// Page cache.
    pub cached_bytes: u64,
    /// Total swap space.
    pub swap_total_bytes: u64,
    /// Unused swap space.
    pub swap_free_bytes: u64,
}

impl MemInfo {
    /// Parses the text of `/proc/meminfo`.
    pub fn parse(text: &str) -> Result<Self, MemoryError> {
        let mut fields: HashMap<&str, u64> = HashMap::new();
        for line in text.lines() {
            let Some((key, rest)) = line.split_once(':') else {
                continue;
            };
            let mut tokens = rest.split_whitespace();
            let Some(number) = tokens.next() else {
                continue;
            };
            let value: u64 = number.parse().map_err(|_| MemoryError::InvalidNumber {
                field: key.trim().to_string(),
                value: number.to_string(),
            })?;
            let multiplier = if tokens.next() == Some("kB") { 1024 } else { 1 };
            fields.insert(key.trim(), value.saturating_mul(multiplier));
        }

        let total = *fields
            .get("MemTotal")
            .ok_or(MemoryError::MissingField("MemTotal"))?;
        let free = *fields
            .get("MemFree")
            .ok_or(MemoryError::MissingField("MemFree"))?;
        let get = |name: &str| fields.get(name).copied().unwrap_or(0);
        let buffers = get("Buffers");
        let cached = get("Cached");
        // Kernels before 3.14 have no MemAvailable; estimate it.
        let available = fields
            .get("MemAvailable")
            .copied()
            .unwrap_or_else(|| free.saturating_add(buffers).saturating_add(cached));

        Ok(Self {
            total_bytes: total,
            free_bytes: free,
            available_bytes: available.min(total),
            buffers_bytes: buffers,
            cached_bytes: cached,
            swap_total_bytes: get("SwapTotal"),
            swap_free_bytes: get("SwapFree"),
        })
    }

    /// Reads `/proc/meminfo`.
    pub fn read() -> Result<Self, MemoryError> {
        Self::read_from("/proc/meminfo")
    }

    /// Reads a meminfo-formatted file.
    pub fn read_from(path: impl AsRef<Path>) -> Result<Self, MemoryError> {
        Self::parse(&fs::read_to_string(path)?)
    }

    /// Memory in use: total minus available.
    pub fn used_bytes(&self) -> u64 {
        self.total_bytes.saturating_sub(self.available_bytes)
    }

    /// Used memory as a fraction of total, in `0.0..=1.0`.
    pub fn usage_ratio(&self) -> f64 {
        if self.total_bytes == 0 {
            0.0
        } else {
            self.used_bytes() as f64 / self.total_bytes as f64
        }
    }

    /// Swap in use.
    pub fn swap_used_bytes(&self) -> u64 {
        self.swap_total_bytes.saturating_sub(self.swap_free_bytes)
    }
}

/// How urgent memory reclamation is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PressureLevel {
    /// Plenty of memory.
    Normal,
    /// Background work should be reduced and caches trimmed.
    Elevated,
    /// Applications should free memory immediately.
    Critical,
}

/// Thresholds (fraction of memory in use) for pressure levels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PressurePolicy {
    elevated_ratio: f64,
    critical_ratio: f64,
}

impl Default for PressurePolicy {
    fn default() -> Self {
        Self {
            elevated_ratio: 0.80,
            critical_ratio: 0.92,
        }
    }
}

impl PressurePolicy {
    /// Creates a policy; requires `0 < elevated < critical <= 1`.
    pub fn new(elevated_ratio: f64, critical_ratio: f64) -> Result<Self, MemoryError> {
        let valid =
            elevated_ratio > 0.0 && elevated_ratio < critical_ratio && critical_ratio <= 1.0;
        if !valid {
            return Err(MemoryError::InvalidPolicy(
                "thresholds must satisfy 0 < elevated < critical <= 1",
            ));
        }
        Ok(Self {
            elevated_ratio,
            critical_ratio,
        })
    }

    /// Classifies a memory snapshot.
    pub fn classify(&self, info: &MemInfo) -> PressureLevel {
        let ratio = info.usage_ratio();
        if ratio >= self.critical_ratio {
            PressureLevel::Critical
        } else if ratio >= self.elevated_ratio {
            PressureLevel::Elevated
        } else {
            PressureLevel::Normal
        }
    }
}

/// Formats a byte count with binary units, for example `1.5 KiB`.
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
MemTotal:       16000000 kB
MemFree:         2000000 kB
MemAvailable:    8000000 kB
Buffers:          500000 kB
Cached:          4000000 kB
SwapTotal:       2000000 kB
SwapFree:        1500000 kB
HugePages_Total:       0
Hugepagesize:       2048 kB
";

    #[test]
    fn parses_meminfo() {
        let info = MemInfo::parse(SAMPLE).expect("sample parses");
        assert_eq!(info.total_bytes, 16_000_000 * 1024);
        assert_eq!(info.free_bytes, 2_000_000 * 1024);
        assert_eq!(info.available_bytes, 8_000_000 * 1024);
        assert_eq!(info.swap_used_bytes(), 500_000 * 1024);
        assert_eq!(info.used_bytes(), 8_000_000 * 1024);
        assert!((info.usage_ratio() - 0.5).abs() < 1e-9);
    }

    #[test]
    fn estimates_available_on_old_kernels() {
        let text = "MemTotal: 1000 kB\nMemFree: 100 kB\nBuffers: 50 kB\nCached: 150 kB\n";
        let info = MemInfo::parse(text).expect("parses");
        assert_eq!(info.available_bytes, 300 * 1024);
    }

    #[test]
    fn reports_missing_and_invalid_fields() {
        assert!(matches!(
            MemInfo::parse("MemFree: 1 kB\n"),
            Err(MemoryError::MissingField("MemTotal"))
        ));
        assert!(matches!(
            MemInfo::parse("MemTotal: lots kB\n"),
            Err(MemoryError::InvalidNumber { .. })
        ));
    }

    #[test]
    fn classifies_pressure() {
        let policy = PressurePolicy::default();
        let mut info = MemInfo {
            total_bytes: 100,
            available_bytes: 50,
            ..MemInfo::default()
        };
        assert_eq!(policy.classify(&info), PressureLevel::Normal);
        info.available_bytes = 15;
        assert_eq!(policy.classify(&info), PressureLevel::Elevated);
        info.available_bytes = 5;
        assert_eq!(policy.classify(&info), PressureLevel::Critical);
    }

    #[test]
    fn validates_policy() {
        assert!(PressurePolicy::new(0.5, 0.9).is_ok());
        assert!(PressurePolicy::new(0.9, 0.5).is_err());
        assert!(PressurePolicy::new(0.0, 0.5).is_err());
        assert!(PressurePolicy::new(0.5, 1.1).is_err());
    }

    #[test]
    fn formats_bytes() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1536), "1.5 KiB");
        assert_eq!(format_bytes(1 << 30), "1.0 GiB");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn reads_the_real_meminfo() {
        let info = MemInfo::read().expect("/proc/meminfo is readable");
        assert!(info.total_bytes > 0);
    }
}
