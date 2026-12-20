//! Static and slow-changing system information.

use std::fs;

use rustnt_memory::MemInfo;

use crate::error::SystemError;

/// A snapshot of system information.
#[derive(Debug, Clone)]
pub struct SystemInfo {
    /// Host name.
    pub hostname: String,
    /// Kernel release string, for example `6.8.0`.
    pub kernel_release: String,
    /// `PRETTY_NAME` from `/etc/os-release`, if present.
    pub os_pretty_name: Option<String>,
    /// Seconds since boot.
    pub uptime_secs: f64,
    /// CPU model name, if the platform reports one.
    pub cpu_model: Option<String>,
    /// Number of logical CPUs.
    pub cpu_count: usize,
    /// Load averages over 1, 5 and 15 minutes.
    pub load_average: [f64; 3],
    /// Memory statistics.
    pub memory: MemInfo,
}

impl SystemInfo {
    /// Collects information from `/proc` and `/etc`. Uptime, load average and
    /// memory are required; everything else falls back to a default.
    pub fn collect() -> Result<Self, SystemError> {
        let uptime_secs = parse_uptime(&read_file("/proc/uptime")?)?;
        let load_average = parse_loadavg(&read_file("/proc/loadavg")?)?;
        let memory = MemInfo::read()?;

        let hostname = fs::read_to_string("/proc/sys/kernel/hostname")
            .map(|text| text.trim().to_string())
            .unwrap_or_else(|_| "unknown".to_string());
        let kernel_release = fs::read_to_string("/proc/sys/kernel/osrelease")
            .map(|text| text.trim().to_string())
            .unwrap_or_else(|_| "unknown".to_string());
        let os_pretty_name = fs::read_to_string("/etc/os-release")
            .ok()
            .and_then(|text| parse_os_release_pretty_name(&text));
        let cpuinfo = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
        let cpu_count = match count_cpus(&cpuinfo) {
            0 => std::thread::available_parallelism().map_or(1, |count| count.get()),
            count => count,
        };

        Ok(Self {
            hostname,
            kernel_release,
            os_pretty_name,
            uptime_secs,
            cpu_model: parse_cpu_model(&cpuinfo),
            cpu_count,
            load_average,
            memory,
        })
    }
}

fn read_file(path: &str) -> Result<String, SystemError> {
    fs::read_to_string(path).map_err(|source| SystemError::Io {
        path: path.to_string(),
        source,
    })
}

/// Parses `/proc/uptime` and returns seconds since boot.
pub fn parse_uptime(text: &str) -> Result<f64, SystemError> {
    text.split_whitespace()
        .next()
        .and_then(|token| token.parse::<f64>().ok())
        .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
        .ok_or_else(|| SystemError::Parse {
            what: "uptime",
            detail: format!("unexpected content '{}'", text.trim()),
        })
}

/// Parses `/proc/loadavg` and returns the three load averages.
pub fn parse_loadavg(text: &str) -> Result<[f64; 3], SystemError> {
    let mut values = [0.0; 3];
    let mut tokens = text.split_whitespace();
    for slot in &mut values {
        *slot = tokens
            .next()
            .and_then(|token| token.parse::<f64>().ok())
            .ok_or_else(|| SystemError::Parse {
                what: "loadavg",
                detail: format!("unexpected content '{}'", text.trim()),
            })?;
    }
    Ok(values)
}

/// Counts `processor` entries in `/proc/cpuinfo`.
pub fn count_cpus(cpuinfo: &str) -> usize {
    cpuinfo
        .lines()
        .filter(|line| {
            line.split_once(':')
                .is_some_and(|(key, _)| key.trim() == "processor")
        })
        .count()
}

/// Returns the CPU model from `/proc/cpuinfo` (`model name`, else `Hardware`).
pub fn parse_cpu_model(cpuinfo: &str) -> Option<String> {
    find_cpuinfo_value(cpuinfo, "model name").or_else(|| find_cpuinfo_value(cpuinfo, "Hardware"))
}

fn find_cpuinfo_value(cpuinfo: &str, wanted: &str) -> Option<String> {
    cpuinfo.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        let value = value.trim();
        (key.trim() == wanted && !value.is_empty()).then(|| value.to_string())
    })
}

/// Returns `PRETTY_NAME` from the text of `/etc/os-release`.
pub fn parse_os_release_pretty_name(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let value = line.strip_prefix("PRETTY_NAME=")?;
        let value = value.trim().trim_matches('"').trim_matches('\'');
        (!value.is_empty()).then(|| value.to_string())
    })
}

/// Formats seconds as `Xd HHh MMm`, omitting the day part when zero.
pub fn format_uptime(seconds: f64) -> String {
    let total_minutes = (seconds.max(0.0) / 60.0) as u64;
    let days = total_minutes / (60 * 24);
    let hours = (total_minutes / 60) % 24;
    let minutes = total_minutes % 60;
    if days > 0 {
        format!("{days}d {hours:02}h {minutes:02}m")
    } else {
        format!("{hours:02}h {minutes:02}m")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_uptime() {
        assert_eq!(
            parse_uptime("350735.47 234388.90\n").expect("parses"),
            350735.47
        );
        assert!(parse_uptime("").is_err());
        assert!(parse_uptime("-5 3").is_err());
        assert!(parse_uptime("abc").is_err());
    }

    #[test]
    fn parses_loadavg() {
        let load = parse_loadavg("0.20 0.18 0.12 1/80 11206\n").expect("parses");
        assert_eq!(load, [0.20, 0.18, 0.12]);
        assert!(parse_loadavg("0.1 0.2").is_err());
    }

    #[test]
    fn parses_cpuinfo() {
        let text = "processor\t: 0\nmodel name\t: Example CPU @ 3.0GHz\n\nprocessor\t: 1\nmodel name\t: Example CPU @ 3.0GHz\n";
        assert_eq!(count_cpus(text), 2);
        assert_eq!(
            parse_cpu_model(text).as_deref(),
            Some("Example CPU @ 3.0GHz")
        );
        let arm = "processor\t: 0\nHardware\t: Example SoC\n";
        assert_eq!(parse_cpu_model(arm).as_deref(), Some("Example SoC"));
        assert_eq!(parse_cpu_model("processor\t: 0\n"), None);
    }

    #[test]
    fn parses_os_release() {
        let text = "NAME=\"Example\"\nPRETTY_NAME=\"Example Linux 1.0\"\nID=example\n";
        assert_eq!(
            parse_os_release_pretty_name(text).as_deref(),
            Some("Example Linux 1.0")
        );
        assert_eq!(parse_os_release_pretty_name("NAME=x\n"), None);
    }

    #[test]
    fn formats_uptime() {
        assert_eq!(format_uptime(59.0), "00h 00m");
        assert_eq!(format_uptime(3600.0 * 5.0 + 120.0), "05h 02m");
        assert_eq!(
            format_uptime(86400.0 * 2.0 + 3600.0 * 3.0 + 14.0 * 60.0),
            "2d 03h 14m"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn collects_real_system_info() {
        if std::fs::read_to_string("/proc/stat").is_err() {
            eprintln!(
                "skipped: /proc/stat is not readable here (restricted, for example on Android)"
            );
            return;
        }
        let info = SystemInfo::collect().expect("collect on linux");
        assert!(info.cpu_count >= 1);
        assert!(info.memory.total_bytes > 0);
        assert!(info.uptime_secs > 0.0);
    }
}
