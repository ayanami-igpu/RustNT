//! Process inspection through the `/proc` filesystem.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;

/// Errors produced by this crate.
#[derive(Debug)]
pub enum ProcessError {
    /// Reading a `/proc` entry failed. `pid` is `None` for the root directory.
    Io {
        /// Process id, when the failure concerns one process.
        pid: Option<u32>,
        /// Underlying error.
        source: io::Error,
    },
    /// A `/proc` file did not have the expected format.
    Malformed(String),
}

impl fmt::Display for ProcessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io {
                pid: Some(pid),
                source,
            } => write!(f, "cannot read process {pid}: {source}"),
            Self::Io { pid: None, source } => write!(f, "cannot read process table: {source}"),
            Self::Malformed(reason) => write!(f, "malformed process data: {reason}"),
        }
    }
}

impl std::error::Error for ProcessError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Malformed(_) => None,
        }
    }
}

/// Scheduler state of a process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessState {
    /// Running or runnable.
    Running,
    /// Interruptible sleep.
    Sleeping,
    /// Uninterruptible disk sleep.
    DiskSleep,
    /// Terminated but not yet reaped.
    Zombie,
    /// Stopped by a signal.
    Stopped,
    /// Stopped by a tracer.
    TracingStop,
    /// Dead.
    Dead,
    /// Idle kernel thread.
    Idle,
    /// Any state this crate does not know.
    Unknown,
}

impl ProcessState {
    /// Maps the single-letter state code used by the kernel.
    pub fn from_code(code: char) -> Self {
        match code {
            'R' => Self::Running,
            'S' => Self::Sleeping,
            'D' => Self::DiskSleep,
            'Z' => Self::Zombie,
            'T' => Self::Stopped,
            't' => Self::TracingStop,
            'X' | 'x' => Self::Dead,
            'I' => Self::Idle,
            _ => Self::Unknown,
        }
    }

    /// A short human-readable label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Sleeping => "sleeping",
            Self::DiskSleep => "disk-sleep",
            Self::Zombie => "zombie",
            Self::Stopped => "stopped",
            Self::TracingStop => "tracing-stop",
            Self::Dead => "dead",
            Self::Idle => "idle",
            Self::Unknown => "unknown",
        }
    }
}

/// Fields extracted from `/proc/<pid>/stat`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatFields {
    /// Executable name (the `comm` field).
    pub name: String,
    /// Scheduler state.
    pub state: ProcessState,
    /// Parent process id.
    pub parent_pid: u32,
    /// CPU time in user mode, in clock ticks.
    pub user_ticks: u64,
    /// CPU time in kernel mode, in clock ticks.
    pub system_ticks: u64,
    /// Number of threads.
    pub threads: u64,
    /// Start time after boot, in clock ticks.
    pub start_ticks: u64,
}

/// Information about one process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessInfo {
    /// Process id.
    pub pid: u32,
    /// Executable name.
    pub name: String,
    /// Scheduler state.
    pub state: ProcessState,
    /// Parent process id.
    pub parent_pid: u32,
    /// Real user id, when available.
    pub uid: Option<u32>,
    /// Number of threads.
    pub threads: u64,
    /// Resident set size in bytes (0 for kernel threads).
    pub resident_bytes: u64,
    /// CPU time in user mode, in clock ticks.
    pub user_ticks: u64,
    /// CPU time in kernel mode, in clock ticks.
    pub system_ticks: u64,
    /// Start time after boot, in clock ticks.
    pub start_ticks: u64,
    /// Command line with arguments joined by spaces (empty for kernel threads).
    pub command_line: String,
}

/// Parses the text of `/proc/<pid>/stat`.
///
/// The executable name may contain spaces and parentheses, so the name is the
/// text between the first `(` and the last `)`.
pub fn parse_stat(text: &str) -> Result<StatFields, ProcessError> {
    let open = text
        .find('(')
        .ok_or_else(|| ProcessError::Malformed("stat has no '('".to_string()))?;
    let close = text
        .rfind(')')
        .ok_or_else(|| ProcessError::Malformed("stat has no ')'".to_string()))?;
    if close < open {
        return Err(ProcessError::Malformed(
            "stat has misplaced parentheses".to_string(),
        ));
    }

    let name = text[open + 1..close].to_string();
    let rest: Vec<&str> = text[close + 1..].split_whitespace().collect();
    let field = |index: usize| -> Result<&str, ProcessError> {
        rest.get(index).copied().ok_or_else(|| {
            ProcessError::Malformed(format!("stat has too few fields (needed index {index})"))
        })
    };

    // Indexes are relative to the first field after the closing parenthesis,
    // which is field 3 (state) in proc(5).
    let state = field(0)?.chars().next().unwrap_or('?');
    Ok(StatFields {
        name,
        state: ProcessState::from_code(state),
        parent_pid: parse_number(field(1)?, "ppid")?,
        user_ticks: parse_number(field(11)?, "utime")?,
        system_ticks: parse_number(field(12)?, "stime")?,
        threads: parse_number(field(17)?, "num_threads")?,
        start_ticks: parse_number(field(19)?, "starttime")?,
    })
}

fn parse_number<T: FromStr>(text: &str, what: &str) -> Result<T, ProcessError> {
    text.parse().map_err(|_| {
        ProcessError::Malformed(format!("stat field {what} is not a number: '{text}'"))
    })
}

/// Extracts `VmRSS` (in KiB) from the text of `/proc/<pid>/status`.
pub fn parse_status_rss_kib(text: &str) -> Option<u64> {
    status_value(text, "VmRSS:")?.parse().ok()
}

/// Extracts the real uid from the text of `/proc/<pid>/status`.
pub fn parse_status_uid(text: &str) -> Option<u32> {
    status_value(text, "Uid:")?.parse().ok()
}

fn status_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .find_map(|line| line.strip_prefix(key))?
        .split_whitespace()
        .next()
}

/// Decodes `/proc/<pid>/cmdline` (NUL-separated) into a space-joined string.
pub fn decode_cmdline(bytes: &[u8]) -> String {
    bytes
        .split(|byte| *byte == 0)
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf8_lossy(part).into_owned())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Reader for a `/proc`-style directory tree.
#[derive(Debug, Clone)]
pub struct ProcFs {
    root: PathBuf,
}

impl Default for ProcFs {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcFs {
    /// Uses the real `/proc`.
    pub fn new() -> Self {
        Self::with_root("/proc")
    }

    /// Uses another directory with the same layout (for tests).
    pub fn with_root(root: impl AsRef<Path>) -> Self {
        Self {
            root: root.as_ref().to_path_buf(),
        }
    }

    /// Reads one process.
    pub fn read(&self, pid: u32) -> Result<ProcessInfo, ProcessError> {
        let base = self.root.join(pid.to_string());
        let stat_text =
            fs::read_to_string(base.join("stat")).map_err(|source| ProcessError::Io {
                pid: Some(pid),
                source,
            })?;
        let stat = parse_stat(&stat_text)?;
        let status_text = fs::read_to_string(base.join("status")).unwrap_or_default();
        let command_line = fs::read(base.join("cmdline"))
            .map(|bytes| decode_cmdline(&bytes))
            .unwrap_or_default();

        Ok(ProcessInfo {
            pid,
            name: stat.name,
            state: stat.state,
            parent_pid: stat.parent_pid,
            uid: parse_status_uid(&status_text),
            threads: stat.threads,
            resident_bytes: parse_status_rss_kib(&status_text)
                .unwrap_or(0)
                .saturating_mul(1024),
            user_ticks: stat.user_ticks,
            system_ticks: stat.system_ticks,
            start_ticks: stat.start_ticks,
            command_line,
        })
    }

    /// Lists all processes, sorted by pid. Processes that exit or become
    /// unreadable while listing are skipped.
    pub fn list(&self) -> Result<Vec<ProcessInfo>, ProcessError> {
        let entries =
            fs::read_dir(&self.root).map_err(|source| ProcessError::Io { pid: None, source })?;
        let mut processes = Vec::new();
        for entry in entries.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|name| name.parse::<u32>().ok())
            else {
                continue;
            };
            match self.read(pid) {
                Ok(info) => processes.push(info),
                Err(ProcessError::Io { .. }) => continue,
                Err(other) => return Err(other),
            }
        }
        processes.sort_by_key(|process| process.pid);
        Ok(processes)
    }
}

/// Sorts processes by resident memory, largest first.
pub fn sort_by_resident_desc(processes: &mut [ProcessInfo]) {
    processes.sort_by(|a, b| {
        b.resident_bytes
            .cmp(&a.resident_bytes)
            .then_with(|| a.pid.cmp(&b.pid))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_testutil::TempDir;

    const STAT: &str =
        "42 (demo (weird) proc) S 1 42 42 0 -1 0 0 0 0 0 10 5 0 0 20 0 2 0 900 0 0\n";
    const STATUS: &str = "Name:\tdemo\nUid:\t1000\t1000\t1000\t1000\nVmRSS:\t   2048 kB\n";

    #[test]
    fn parses_stat_with_tricky_name() {
        let stat = parse_stat(STAT).expect("stat parses");
        assert_eq!(stat.name, "demo (weird) proc");
        assert_eq!(stat.state, ProcessState::Sleeping);
        assert_eq!(stat.parent_pid, 1);
        assert_eq!(stat.user_ticks, 10);
        assert_eq!(stat.system_ticks, 5);
        assert_eq!(stat.threads, 2);
        assert_eq!(stat.start_ticks, 900);
    }

    #[test]
    fn rejects_malformed_stat() {
        assert!(parse_stat("no parentheses here").is_err());
        assert!(parse_stat("1 (short) S 1").is_err());
        assert!(parse_stat("1 (bad) S x 1 1 0 -1 0 0 0 0 0 1 1 0 0 20 0 1 0 1").is_err());
    }

    #[test]
    fn parses_status_fields() {
        assert_eq!(parse_status_rss_kib(STATUS), Some(2048));
        assert_eq!(parse_status_uid(STATUS), Some(1000));
        assert_eq!(parse_status_rss_kib("Name:\tkthreadd\n"), None);
    }

    #[test]
    fn decodes_cmdline() {
        assert_eq!(
            decode_cmdline(b"demo\0--flag\0value\0"),
            "demo --flag value"
        );
        assert_eq!(decode_cmdline(b""), "");
    }

    #[test]
    fn maps_state_codes() {
        assert_eq!(ProcessState::from_code('R'), ProcessState::Running);
        assert_eq!(ProcessState::from_code('Z'), ProcessState::Zombie);
        assert_eq!(ProcessState::from_code('?'), ProcessState::Unknown);
        assert_eq!(ProcessState::Zombie.label(), "zombie");
    }

    #[test]
    fn lists_a_fake_proc_tree() {
        let dir = TempDir::new("rustnt-process").expect("temp dir");
        dir.write("42/stat", STAT).expect("write stat");
        dir.write("42/status", STATUS).expect("write status");
        dir.write("42/cmdline", "demo\0--flag\0")
            .expect("write cmdline");
        dir.write(
            "7/stat",
            "7 (kthread) I 2 0 0 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 5 0 0\n",
        )
        .expect("write kernel thread");
        dir.write("not-a-pid/stat", "junk").expect("write junk");
        dir.write("99/status", "Name:\tbroken\n")
            .expect("process without stat");

        let procs = ProcFs::with_root(dir.path()).list().expect("list");
        assert_eq!(procs.len(), 2);
        assert_eq!(procs[0].pid, 7);
        assert_eq!(procs[0].resident_bytes, 0);
        assert_eq!(procs[0].command_line, "");
        assert_eq!(procs[1].pid, 42);
        assert_eq!(procs[1].uid, Some(1000));
        assert_eq!(procs[1].resident_bytes, 2048 * 1024);
        assert_eq!(procs[1].command_line, "demo --flag");
    }

    #[test]
    fn sorts_by_resident_memory() {
        let make = |pid: u32, resident_bytes: u64| ProcessInfo {
            pid,
            name: format!("p{pid}"),
            state: ProcessState::Sleeping,
            parent_pid: 1,
            uid: None,
            threads: 1,
            resident_bytes,
            user_ticks: 0,
            system_ticks: 0,
            start_ticks: 0,
            command_line: String::new(),
        };
        let mut procs = vec![make(1, 10), make(2, 30), make(3, 30), make(4, 20)];
        sort_by_resident_desc(&mut procs);
        let order: Vec<u32> = procs.iter().map(|p| p.pid).collect();
        assert_eq!(order, vec![2, 3, 4, 1]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn reads_the_current_process() {
        let info = ProcFs::new()
            .read(std::process::id())
            .expect("own process is readable");
        assert!(!info.name.is_empty());
        assert!(info.resident_bytes > 0);
    }
}
