//! Crash reports.
//!
//! [`install_panic_hook`] writes a report file for every panic, then runs the
//! previous hook so the normal message still appears. Reports stay on the
//! machine: nothing is sent anywhere.

use std::backtrace::Backtrace;
use std::fs;
use std::io;
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// A crash report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashReport {
    /// Program that crashed.
    pub program: String,
    /// Its version.
    pub version: String,
    /// Seconds since the Unix epoch.
    pub timestamp: u64,
    /// Process id.
    pub pid: u32,
    /// The panic message.
    pub message: String,
    /// `file:line:column` of the panic, if known.
    pub location: String,
    /// Backtrace text (empty if unavailable).
    pub backtrace: String,
}

impl CrashReport {
    /// Renders the report as text.
    pub fn render(&self) -> String {
        format!(
            "Crash report\nprogram: {}\nversion: {}\ntime: {} (Unix seconds)\npid: {}\nlocation: {}\nmessage: {}\n\nbacktrace:\n{}\n",
            self.program, self.version, self.timestamp, self.pid, self.location, self.message, self.backtrace
        )
    }

    /// The file name for this report. Sorts by time; the program name is
    /// reduced to safe characters.
    pub fn file_name(&self) -> String {
        let program: String = self
            .program
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .take(40)
            .collect();
        format!("crash-{:012}-{}-{}.txt", self.timestamp, program, self.pid)
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Builds a report from a panic.
pub fn report_from_panic(program: &str, version: &str, info: &PanicHookInfo<'_>) -> CrashReport {
    let payload = info.payload();
    let message = payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "(non-text panic payload)".to_string());
    CrashReport {
        program: program.to_string(),
        version: version.to_string(),
        timestamp: now(),
        pid: std::process::id(),
        message,
        location: info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_default(),
        backtrace: Backtrace::force_capture().to_string(),
    }
}

/// Writes a report into `dir` (created if needed) and returns its path.
pub fn write_report(dir: &Path, report: &CrashReport) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let path = dir.join(report.file_name());
    fs::write(&path, report.render())?;
    Ok(path)
}

/// Lists report files in `dir`, oldest first. A missing directory is empty.
pub fn list_reports(dir: &Path) -> io::Result<Vec<PathBuf>> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut reports = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name.starts_with("crash-") && name.ends_with(".txt") {
            reports.push(path);
        }
    }
    reports.sort();
    Ok(reports)
}

/// Deletes the oldest reports so at most `keep` remain; returns how many were
/// deleted.
pub fn prune_reports(dir: &Path, keep: usize) -> io::Result<usize> {
    let reports = list_reports(dir)?;
    let excess = reports.len().saturating_sub(keep);
    for path in &reports[..excess] {
        fs::remove_file(path)?;
    }
    Ok(excess)
}

/// Installs a panic hook that writes a report to `dir`, keeps at most `keep`
/// reports, and then calls the previous hook. Failures to write are reported
/// on stderr and never cause a second panic.
pub fn install_panic_hook(program: &str, version: &str, dir: PathBuf, keep: usize) {
    let program = program.to_string();
    let version = version.to_string();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let report = report_from_panic(&program, &version, info);
        match write_report(&dir, &report) {
            Ok(path) => eprintln!("{program} crashed; report saved to {}", path.display()),
            Err(error) => eprintln!("{program} crashed; could not save a report: {error}"),
        }
        let _ = prune_reports(&dir, keep);
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_testutil::TempDir;

    fn sample(timestamp: u64, program: &str) -> CrashReport {
        CrashReport {
            program: program.to_string(),
            version: "0.0".to_string(),
            timestamp,
            pid: 42,
            message: "boom".to_string(),
            location: "src/main.rs:1:1".to_string(),
            backtrace: "frame".to_string(),
        }
    }

    #[test]
    fn reports_render_and_have_safe_sortable_names() {
        let report = sample(1_700_000_000, "my app/../x");
        let text = report.render();
        assert!(text.contains("program: my app/../x") && text.contains("message: boom"));
        let name = report.file_name();
        assert_eq!(name, "crash-001700000000-my_app____x-42.txt");
        assert!(!name.contains('/'));
        assert!(sample(9, "a").file_name() < sample(10, "a").file_name());
    }

    #[test]
    fn write_list_and_prune() {
        let dir = TempDir::new("crash").expect("tempdir");
        let reports = dir.path().join("reports");
        assert!(list_reports(&reports).expect("missing dir").is_empty());
        for t in [30, 10, 20, 40] {
            write_report(&reports, &sample(t, "app")).expect("write");
        }
        fs::write(reports.join("notes.txt"), "keep").expect("other file");
        assert_eq!(list_reports(&reports).expect("list").len(), 4);
        assert_eq!(prune_reports(&reports, 2).expect("prune"), 2);
        let left = list_reports(&reports).expect("list");
        assert!(left[0].to_string_lossy().contains("000000000030"));
        assert!(left[1].to_string_lossy().contains("000000000040"));
        assert!(
            reports.join("notes.txt").exists(),
            "unrelated files are never deleted"
        );
        assert_eq!(prune_reports(&reports, 10).expect("prune"), 0);
    }

    #[test]
    fn the_panic_hook_writes_a_report() {
        let dir = TempDir::new("crash-hook").expect("tempdir");
        let reports = dir.path().to_path_buf();
        let original = std::panic::take_hook();
        install_panic_hook("hook-test", "1.2.3", reports.clone(), 5);
        let result = std::panic::catch_unwind(|| {
            panic!("deliberate test panic");
        });
        // Restore the previous behavior for the other tests.
        let _ = std::panic::take_hook();
        std::panic::set_hook(original);
        assert!(result.is_err());
        let files = list_reports(&reports).expect("list");
        let ours: Vec<_> = files
            .iter()
            .filter(|p| p.to_string_lossy().contains("hook-test"))
            .collect();
        assert_eq!(ours.len(), 1);
        let text = fs::read_to_string(ours[0]).expect("read");
        assert!(text.contains("deliberate test panic"));
        assert!(text.contains("version: 1.2.3"));
        assert!(text.contains("crash.rs"), "location points at this file");
    }
}
