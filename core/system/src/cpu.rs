//! CPU time counters from `/proc/stat`.

use std::fs;

use crate::error::SystemError;

/// Aggregate CPU time counters, in clock ticks since boot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CpuTimes {
    /// Time in user mode.
    pub user: u64,
    /// Time in user mode with low priority.
    pub nice: u64,
    /// Time in kernel mode.
    pub system: u64,
    /// Idle time.
    pub idle: u64,
    /// Time waiting for I/O.
    pub iowait: u64,
    /// Time servicing interrupts.
    pub irq: u64,
    /// Time servicing soft interrupts.
    pub softirq: u64,
    /// Time stolen by the hypervisor.
    pub steal: u64,
}

impl CpuTimes {
    /// Parses the aggregate `cpu ` line of `/proc/stat`.
    pub fn parse_proc_stat(text: &str) -> Result<Self, SystemError> {
        let parse_error = |detail: String| SystemError::Parse {
            what: "cpu stat",
            detail,
        };
        let line = text
            .lines()
            .find(|line| line.starts_with("cpu "))
            .ok_or_else(|| parse_error("missing aggregate 'cpu' line".to_string()))?;

        let mut values = [0u64; 8];
        let mut count = 0;
        for (slot, token) in values.iter_mut().zip(line.split_whitespace().skip(1)) {
            *slot = token
                .parse()
                .map_err(|_| parse_error(format!("invalid number '{token}'")))?;
            count += 1;
        }
        if count < 4 {
            return Err(parse_error("fewer than 4 counters".to_string()));
        }

        Ok(Self {
            user: values[0],
            nice: values[1],
            system: values[2],
            idle: values[3],
            iowait: values[4],
            irq: values[5],
            softirq: values[6],
            steal: values[7],
        })
    }

    /// Reads `/proc/stat`.
    pub fn read() -> Result<Self, SystemError> {
        let text = fs::read_to_string("/proc/stat").map_err(|source| SystemError::Io {
            path: "/proc/stat".to_string(),
            source,
        })?;
        Self::parse_proc_stat(&text)
    }

    /// Sum of all counters.
    pub fn total(&self) -> u64 {
        self.user
            .saturating_add(self.nice)
            .saturating_add(self.system)
            .saturating_add(self.idle)
            .saturating_add(self.iowait)
            .saturating_add(self.irq)
            .saturating_add(self.softirq)
            .saturating_add(self.steal)
    }

    /// Idle plus I/O wait.
    pub fn idle_total(&self) -> u64 {
        self.idle.saturating_add(self.iowait)
    }

    /// CPU utilization between an earlier sample and this one, in `0.0..=1.0`.
    pub fn usage_since(&self, earlier: &CpuTimes) -> f64 {
        let total = self.total().saturating_sub(earlier.total());
        if total == 0 {
            return 0.0;
        }
        let idle = self.idle_total().saturating_sub(earlier.idle_total());
        let busy = total.saturating_sub(idle);
        busy as f64 / total as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAT: &str = "cpu  100 10 50 800 20 5 5 10 0 0\ncpu0 50 5 25 400 10 2 3 5 0 0\nintr 1\n";

    #[test]
    fn parses_aggregate_line() {
        let times = CpuTimes::parse_proc_stat(STAT).expect("parses");
        assert_eq!(times.user, 100);
        assert_eq!(times.idle, 800);
        assert_eq!(times.steal, 10);
        assert_eq!(times.total(), 1000);
        assert_eq!(times.idle_total(), 820);
    }

    #[test]
    fn computes_usage_between_samples() {
        let earlier = CpuTimes {
            user: 100,
            idle: 900,
            ..CpuTimes::default()
        };
        let later = CpuTimes {
            user: 150,
            idle: 950,
            ..CpuTimes::default()
        };
        assert!((later.usage_since(&earlier) - 0.5).abs() < 1e-9);
        assert_eq!(later.usage_since(&later), 0.0);
    }

    #[test]
    fn rejects_bad_input() {
        assert!(CpuTimes::parse_proc_stat("cpu0 1 2 3 4\n").is_err());
        assert!(CpuTimes::parse_proc_stat("cpu  1 2\n").is_err());
        assert!(CpuTimes::parse_proc_stat("cpu  a b c d\n").is_err());
    }
}
