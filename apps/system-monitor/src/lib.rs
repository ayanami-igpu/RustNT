//! System monitor engine.
//!
//! A [`Sampler`] turns raw `/proc` readings into [`Snapshot`]s with CPU
//! percentages (which need two samples), a [`History`] keeps recent values for
//! graphs, and [`view`] sorts and filters the process table.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::fs;

use rustnt_memory::MemInfo;
use rustnt_process::{ProcFs, ProcessInfo};
use rustnt_system::cpu::CpuTimes;

/// Error reading system state.
#[derive(Debug)]
pub struct MonitorError(String);

impl fmt::Display for MonitorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for MonitorError {}

/// One process row with its CPU usage.
#[derive(Debug, Clone, PartialEq)]
pub struct ProcessRow {
    /// Raw process information.
    pub info: ProcessInfo,
    /// CPU usage since the previous sample, in percent of one core
    /// (can exceed 100 for multi-threaded programs). Zero on the first sample.
    pub cpu_percent: f64,
}

/// A point-in-time view of the system.
#[derive(Debug, Clone)]
pub struct Snapshot {
    /// Overall CPU utilization since the previous sample, `0.0..=1.0`.
    pub cpu_usage: f64,
    /// Memory state.
    pub memory: MemInfo,
    /// All processes.
    pub processes: Vec<ProcessRow>,
}

/// CPU percent of one core for a process that used `process_ticks` while all
/// cores together advanced `total_ticks`.
pub fn process_cpu_percent(process_ticks: u64, total_ticks: u64, cpus: usize) -> f64 {
    if total_ticks == 0 {
        return 0.0;
    }
    process_ticks as f64 / total_ticks as f64 * cpus.max(1) as f64 * 100.0
}

/// Produces snapshots, remembering the previous sample.
#[derive(Debug)]
pub struct Sampler {
    procfs: ProcFs,
    cpus: usize,
    previous_cpu: Option<CpuTimes>,
    /// pid -> (start_ticks, cpu ticks); the start time detects pid reuse.
    previous_ticks: HashMap<u32, (u64, u64)>,
}

impl Sampler {
    /// Creates a sampler for the real system.
    pub fn new() -> Self {
        let cpus = fs::read_to_string("/proc/cpuinfo")
            .map(|text| rustnt_system::info::count_cpus(&text))
            .unwrap_or(1);
        Self::with_parts(ProcFs::new(), cpus)
    }

    /// Creates a sampler with a custom `/proc` reader and CPU count.
    pub fn with_parts(procfs: ProcFs, cpus: usize) -> Self {
        Self {
            procfs,
            cpus: cpus.max(1),
            previous_cpu: None,
            previous_ticks: HashMap::new(),
        }
    }

    /// Reads the system and returns a snapshot.
    pub fn sample(&mut self) -> Result<Snapshot, MonitorError> {
        let cpu = CpuTimes::read().map_err(|e| MonitorError(e.to_string()))?;
        let memory = MemInfo::read().map_err(|e| MonitorError(e.to_string()))?;
        let processes = self
            .procfs
            .list()
            .map_err(|e| MonitorError(e.to_string()))?;
        Ok(self.sample_with(cpu, memory, processes))
    }

    /// Builds a snapshot from readings taken by the caller.
    pub fn sample_with(
        &mut self,
        cpu: CpuTimes,
        memory: MemInfo,
        processes: Vec<ProcessInfo>,
    ) -> Snapshot {
        let total_delta = self
            .previous_cpu
            .map_or(0, |earlier| cpu.total().saturating_sub(earlier.total()));
        let cpu_usage = self
            .previous_cpu
            .map_or(0.0, |earlier| cpu.usage_since(&earlier));

        let mut ticks = HashMap::with_capacity(processes.len());
        let rows = processes
            .into_iter()
            .map(|info| {
                let used = info.user_ticks.saturating_add(info.system_ticks);
                let cpu_percent = match self.previous_ticks.get(&info.pid) {
                    Some(&(start, before)) if start == info.start_ticks => {
                        process_cpu_percent(used.saturating_sub(before), total_delta, self.cpus)
                    }
                    _ => 0.0,
                };
                ticks.insert(info.pid, (info.start_ticks, used));
                ProcessRow { info, cpu_percent }
            })
            .collect();
        self.previous_cpu = Some(cpu);
        self.previous_ticks = ticks;
        Snapshot {
            cpu_usage,
            memory,
            processes: rows,
        }
    }
}

impl Default for Sampler {
    fn default() -> Self {
        Self::new()
    }
}

/// A fixed-size window of recent values for a graph.
#[derive(Debug, Clone)]
pub struct History {
    values: VecDeque<f64>,
    capacity: usize,
}

impl History {
    /// Keeps at most `capacity` values (at least one).
    pub fn new(capacity: usize) -> Self {
        Self {
            values: VecDeque::new(),
            capacity: capacity.max(1),
        }
    }

    /// Adds a value, dropping the oldest when full.
    pub fn push(&mut self, value: f64) {
        if self.values.len() == self.capacity {
            self.values.pop_front();
        }
        self.values.push_back(value);
    }

    /// Values from oldest to newest.
    pub fn values(&self) -> Vec<f64> {
        self.values.iter().copied().collect()
    }

    /// Mean of the stored values, or zero when empty.
    pub fn average(&self) -> f64 {
        if self.values.is_empty() {
            0.0
        } else {
            self.values.iter().sum::<f64>() / self.values.len() as f64
        }
    }

    /// Largest stored value, or zero when empty.
    pub fn peak(&self) -> f64 {
        self.values.iter().copied().fold(0.0, f64::max)
    }
}

/// Column to sort the process table by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortBy {
    /// CPU usage, highest first.
    Cpu,
    /// Resident memory, largest first.
    Memory,
    /// Process id, lowest first.
    Pid,
    /// Name, A to Z.
    Name,
}

/// Returns the rows matching `filter` (case-insensitive, against name and
/// command line; empty matches all), sorted, limited to `limit` rows.
pub fn view<'a>(
    rows: &'a [ProcessRow],
    filter: &str,
    sort: SortBy,
    limit: usize,
) -> Vec<&'a ProcessRow> {
    let needle = filter.to_lowercase();
    let mut selected: Vec<&ProcessRow> = rows
        .iter()
        .filter(|row| {
            needle.is_empty()
                || row.info.name.to_lowercase().contains(&needle)
                || row.info.command_line.to_lowercase().contains(&needle)
        })
        .collect();
    selected.sort_by(|a, b| {
        match sort {
            SortBy::Cpu => b.cpu_percent.total_cmp(&a.cpu_percent),
            SortBy::Memory => b.info.resident_bytes.cmp(&a.info.resident_bytes),
            SortBy::Pid => a.info.pid.cmp(&b.info.pid),
            SortBy::Name => a.info.name.to_lowercase().cmp(&b.info.name.to_lowercase()),
        }
        .then(a.info.pid.cmp(&b.info.pid))
    });
    selected.truncate(limit);
    selected
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_process::ProcessState;

    fn process(pid: u32, name: &str, ticks: u64, start: u64, rss: u64) -> ProcessInfo {
        ProcessInfo {
            pid,
            name: name.to_string(),
            state: ProcessState::Sleeping,
            parent_pid: 1,
            uid: Some(1000),
            threads: 1,
            resident_bytes: rss,
            user_ticks: ticks,
            system_ticks: 0,
            start_ticks: start,
            command_line: format!("/usr/bin/{name} --flag"),
        }
    }

    fn cpu(busy: u64, idle: u64) -> CpuTimes {
        CpuTimes {
            user: busy,
            idle,
            ..CpuTimes::default()
        }
    }

    #[test]
    fn process_percent_scales_with_cores() {
        assert_eq!(process_cpu_percent(0, 0, 4), 0.0);
        // 50 of 400 total ticks on a 4-core machine is half of one core.
        assert!((process_cpu_percent(50, 400, 4) - 50.0).abs() < 1e-9);
        assert!((process_cpu_percent(400, 400, 4) - 400.0).abs() < 1e-9);
        assert!((process_cpu_percent(10, 100, 0) - 10.0).abs() < 1e-9);
    }

    #[test]
    fn first_sample_has_no_rates_and_second_does() {
        let mut sampler = Sampler::with_parts(ProcFs::with_root("/nonexistent"), 2);
        let first = sampler.sample_with(
            cpu(100, 900),
            MemInfo::default(),
            vec![process(5, "a", 10, 1, 0)],
        );
        assert_eq!(first.cpu_usage, 0.0);
        assert_eq!(first.processes[0].cpu_percent, 0.0);

        // Total advances 200 ticks (2 cores), 50 of them busy; process used 20.
        let second = sampler.sample_with(
            cpu(150, 1050),
            MemInfo::default(),
            vec![process(5, "a", 30, 1, 0)],
        );
        assert!((second.cpu_usage - 0.25).abs() < 1e-9);
        assert!((second.processes[0].cpu_percent - 20.0).abs() < 1e-9);
    }

    #[test]
    fn pid_reuse_is_not_mistaken_for_a_running_process() {
        let mut sampler = Sampler::with_parts(ProcFs::with_root("/nonexistent"), 1);
        sampler.sample_with(
            cpu(0, 0),
            MemInfo::default(),
            vec![process(7, "old", 500, 1, 0)],
        );
        let next = sampler.sample_with(
            cpu(50, 50),
            MemInfo::default(),
            vec![process(7, "new", 20, 99, 0)],
        );
        assert_eq!(
            next.processes[0].cpu_percent, 0.0,
            "different start time means a new process"
        );
    }

    #[test]
    fn history_is_a_ring_buffer() {
        let mut history = History::new(3);
        assert_eq!(history.average(), 0.0);
        for value in [1.0, 2.0, 3.0, 4.0] {
            history.push(value);
        }
        assert_eq!(history.values(), vec![2.0, 3.0, 4.0]);
        assert!((history.average() - 3.0).abs() < 1e-9);
        assert_eq!(history.peak(), 4.0);
    }

    fn rows() -> Vec<ProcessRow> {
        vec![
            ProcessRow {
                info: process(3, "firefox", 0, 1, 900),
                cpu_percent: 10.0,
            },
            ProcessRow {
                info: process(1, "init", 0, 1, 10),
                cpu_percent: 0.5,
            },
            ProcessRow {
                info: process(2, "Compiler", 0, 1, 400),
                cpu_percent: 80.0,
            },
        ]
    }

    #[test]
    fn view_sorts_filters_and_limits() {
        let rows = rows();
        let pids = |v: Vec<&ProcessRow>| v.iter().map(|r| r.info.pid).collect::<Vec<_>>();
        assert_eq!(pids(view(&rows, "", SortBy::Cpu, 10)), vec![2, 3, 1]);
        assert_eq!(pids(view(&rows, "", SortBy::Memory, 2)), vec![3, 2]);
        assert_eq!(pids(view(&rows, "", SortBy::Pid, 10)), vec![1, 2, 3]);
        assert_eq!(pids(view(&rows, "", SortBy::Name, 10)), vec![2, 3, 1]);
        assert_eq!(pids(view(&rows, "FIRE", SortBy::Pid, 10)), vec![3]);
        assert_eq!(
            pids(view(&rows, "--flag", SortBy::Pid, 10)).len(),
            3,
            "matches the command line"
        );
        assert!(view(&rows, "nothing", SortBy::Pid, 10).is_empty());
    }

    #[test]
    fn sampling_the_real_system_works() {
        if std::fs::read_to_string("/proc/stat").is_err() {
            eprintln!(
                "skipped: /proc/stat is not readable here (restricted, for example on Android)"
            );
            return;
        }
        let mut sampler = Sampler::new();
        let first = sampler.sample().expect("first sample");
        assert!(first.memory.total_bytes > 0);
        assert!(first
            .processes
            .iter()
            .any(|row| row.info.pid == std::process::id()));
        let second = sampler.sample().expect("second sample");
        assert!((0.0..=1.0).contains(&second.cpu_usage));
    }
}
