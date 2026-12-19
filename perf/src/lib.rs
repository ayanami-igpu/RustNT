//! Benchmark harness.
//!
//! Measures a closure many times, summarizes the timings, saves a baseline and
//! compares later runs against it so slowdowns are caught. Timings use
//! `std::time::Instant`; results depend on the machine, so a baseline is only
//! meaningful on the machine that produced it.

use std::collections::BTreeMap;
use std::fmt;
use std::hint::black_box;
use std::time::{Duration, Instant};

pub mod suite;

/// Summary of the timings of one benchmark, in nanoseconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Stats {
    /// Number of samples.
    pub samples: usize,
    /// Fastest sample.
    pub min: u64,
    /// Slowest sample.
    pub max: u64,
    /// Arithmetic mean.
    pub mean: f64,
    /// Median (50th percentile).
    pub median: u64,
    /// 95th percentile.
    pub p95: u64,
    /// Standard deviation.
    pub std_dev: f64,
}

impl Stats {
    /// Summarizes samples; returns `None` for an empty list.
    pub fn from_nanos(mut samples: Vec<u64>) -> Option<Self> {
        if samples.is_empty() {
            return None;
        }
        samples.sort_unstable();
        let count = samples.len();
        let mean = samples.iter().map(|&s| s as f64).sum::<f64>() / count as f64;
        let variance = samples
            .iter()
            .map(|&s| (s as f64 - mean).powi(2))
            .sum::<f64>()
            / count as f64;
        Some(Self {
            samples: count,
            min: samples[0],
            max: samples[count - 1],
            mean,
            median: percentile(&samples, 50),
            p95: percentile(&samples, 95),
            std_dev: variance.sqrt(),
        })
    }
}

/// Nearest-rank percentile of sorted, non-empty samples.
fn percentile(sorted: &[u64], percent: usize) -> u64 {
    let rank = (percent * sorted.len()).div_ceil(100).max(1);
    sorted[rank - 1]
}

/// The result of one benchmark.
#[derive(Debug, Clone, PartialEq)]
pub struct BenchResult {
    /// Benchmark name.
    pub name: String,
    /// Timing summary of one call.
    pub stats: Stats,
}

/// Runs `routine` `warmup` times unmeasured, then `samples` times measured
/// (at least one). The return value is passed through `black_box` so the work
/// is not optimized away.
pub fn bench<T>(
    name: &str,
    warmup: usize,
    samples: usize,
    mut routine: impl FnMut() -> T,
) -> BenchResult {
    for _ in 0..warmup {
        black_box(routine());
    }
    let mut timings = Vec::with_capacity(samples.max(1));
    for _ in 0..samples.max(1) {
        let start = Instant::now();
        black_box(routine());
        timings.push(u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX));
    }
    BenchResult {
        name: name.to_string(),
        stats: Stats::from_nanos(timings).unwrap_or(Stats {
            samples: 0,
            min: 0,
            max: 0,
            mean: 0.0,
            median: 0,
            p95: 0,
            std_dev: 0.0,
        }),
    }
}

/// Formats nanoseconds with a fitting unit, for example `1.50 ms`.
pub fn format_nanos(nanos: u64) -> String {
    let duration = Duration::from_nanos(nanos);
    if nanos < 1_000 {
        format!("{nanos} ns")
    } else if nanos < 1_000_000 {
        format!("{:.2} µs", nanos as f64 / 1_000.0)
    } else if nanos < 1_000_000_000 {
        format!("{:.2} ms", nanos as f64 / 1_000_000.0)
    } else {
        format!("{:.2} s", duration.as_secs_f64())
    }
}

/// Renders results as an aligned text table.
pub fn render_table(results: &[BenchResult]) -> String {
    let width = results
        .iter()
        .map(|r| r.name.len())
        .max()
        .unwrap_or(4)
        .max(4);
    let mut out = format!(
        "{:<width$}  {:>10}  {:>10}  {:>10}  {:>10}\n",
        "name", "median", "p95", "min", "mean"
    );
    for result in results {
        out.push_str(&format!(
            "{:<width$}  {:>10}  {:>10}  {:>10}  {:>10}\n",
            result.name,
            format_nanos(result.stats.median),
            format_nanos(result.stats.p95),
            format_nanos(result.stats.min),
            format_nanos(result.stats.mean as u64),
        ));
    }
    out
}

/// Error reading a baseline.
#[derive(Debug)]
pub struct BaselineError(String);

impl fmt::Display for BaselineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BaselineError {}

/// Median timings saved from an earlier run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Baseline {
    medians: BTreeMap<String, u64>,
}

impl Baseline {
    /// Builds a baseline from results.
    pub fn from_results(results: &[BenchResult]) -> Self {
        Self {
            medians: results
                .iter()
                .map(|r| (section_name(&r.name), r.stats.median))
                .collect(),
        }
    }

    /// Writes the baseline as configuration text, one `[bench.<name>]`
    /// section per benchmark.
    pub fn render(&self) -> String {
        let mut document = rustnt_config::Document::new();
        for (name, nanos) in &self.medians {
            document.set(
                &format!("bench.{name}"),
                "median_ns",
                rustnt_config::Value::Integer(i64::try_from(*nanos).unwrap_or(i64::MAX)),
            );
        }
        document.render()
    }

    /// Reads a baseline written by [`Baseline::render`].
    pub fn parse(text: &str) -> Result<Self, BaselineError> {
        let document = rustnt_config::parse(text).map_err(|e| BaselineError(e.to_string()))?;
        let mut medians = BTreeMap::new();
        for (section, _) in document.sections() {
            let Some(name) = section.strip_prefix("bench.") else {
                continue;
            };
            let nanos = document
                .get_integer(section, "median_ns")
                .and_then(|n| u64::try_from(n).ok())
                .ok_or_else(|| BaselineError(format!("invalid timing for '{name}'")))?;
            medians.insert(name.to_string(), nanos);
        }
        Ok(Self { medians })
    }

    /// The saved median for a benchmark.
    pub fn median(&self, name: &str) -> Option<u64> {
        self.medians.get(&section_name(name)).copied()
    }
}

/// Makes a benchmark name usable as part of a section name.
fn section_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// A benchmark that got slower than allowed.
#[derive(Debug, Clone, PartialEq)]
pub struct Regression {
    /// Benchmark name.
    pub name: String,
    /// Saved median.
    pub baseline: u64,
    /// Current median.
    pub current: u64,
    /// How much slower, in percent.
    pub slower_by_percent: f64,
}

/// Finds benchmarks whose median is more than `threshold_percent` above the
/// baseline. Benchmarks missing from the baseline are ignored, and so are
/// baselines of zero (nothing to compare against).
pub fn find_regressions(
    results: &[BenchResult],
    baseline: &Baseline,
    threshold_percent: f64,
) -> Vec<Regression> {
    results
        .iter()
        .filter_map(|result| {
            let before = baseline.median(&result.name).filter(|&n| n > 0)?;
            let now = result.stats.median;
            let percent = (now as f64 - before as f64) / before as f64 * 100.0;
            (percent > threshold_percent).then(|| Regression {
                name: result.name.clone(),
                baseline: before,
                current: now,
                slower_by_percent: percent,
            })
        })
        .collect()
}

/// Resident memory of this process in bytes, from `/proc/self/status`.
pub fn resident_bytes() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/self/status").ok()?;
    rustnt_process::parse_status_rss_kib(&text).map(|kib| kib * 1024)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(name: &str, median: u64) -> BenchResult {
        BenchResult {
            name: name.to_string(),
            stats: Stats::from_nanos(vec![median]).expect("stats"),
        }
    }

    #[test]
    fn statistics_are_computed_correctly() {
        let stats = Stats::from_nanos((1..=100).collect()).expect("stats");
        assert_eq!((stats.min, stats.max, stats.samples), (1, 100, 100));
        assert_eq!(stats.median, 50);
        assert_eq!(stats.p95, 95);
        assert!((stats.mean - 50.5).abs() < 1e-9);
        assert!((stats.std_dev - 28.866).abs() < 0.01);
        assert!(Stats::from_nanos(Vec::new()).is_none());
        let single = Stats::from_nanos(vec![7]).expect("single");
        assert_eq!(
            (single.median, single.p95, single.std_dev as u64),
            (7, 7, 0)
        );
    }

    #[test]
    fn unsorted_input_is_handled() {
        let stats = Stats::from_nanos(vec![30, 10, 20]).expect("stats");
        assert_eq!((stats.min, stats.median, stats.max), (10, 20, 30));
    }

    #[test]
    fn bench_runs_warmup_and_samples() {
        let mut calls = 0;
        let result = bench("count", 3, 5, || {
            calls += 1;
            calls
        });
        assert_eq!(calls, 8);
        assert_eq!(result.stats.samples, 5);
        assert_eq!(
            bench("zero", 0, 0, || 1).stats.samples,
            1,
            "at least one sample"
        );
    }

    #[test]
    fn durations_are_formatted() {
        assert_eq!(format_nanos(999), "999 ns");
        assert_eq!(format_nanos(1_500), "1.50 µs");
        assert_eq!(format_nanos(2_500_000), "2.50 ms");
        assert_eq!(format_nanos(3_000_000_000), "3.00 s");
    }

    #[test]
    fn baseline_round_trips() {
        let results = [result("a", 100), result("b.c", 2_000)];
        let baseline = Baseline::from_results(&results);
        let parsed = Baseline::parse(&baseline.render()).expect("parse");
        assert_eq!(parsed, baseline);
        assert_eq!(parsed.median("b.c"), Some(2_000));
        assert_eq!(parsed.median("missing"), None);
        assert!(Baseline::parse("[bench.a]\nmedian_ns = \"fast\"\n").is_err());
        assert!(Baseline::parse("[bench.a]\nmedian_ns = -5\n").is_err());
        assert_eq!(Baseline::parse("").expect("empty"), Baseline::default());
    }

    #[test]
    fn regressions_respect_the_threshold() {
        let baseline =
            Baseline::from_results(&[result("fast", 100), result("same", 100), result("zero", 0)]);
        let current = [
            result("fast", 130),
            result("same", 105),
            result("new", 999),
            result("zero", 50),
        ];
        let found = find_regressions(&current, &baseline, 10.0);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "fast");
        assert!((found[0].slower_by_percent - 30.0).abs() < 1e-9);
        assert!(find_regressions(&current, &baseline, 50.0).is_empty());
        assert!(
            find_regressions(&[result("fast", 50)], &baseline, 0.0).is_empty(),
            "faster is fine"
        );
    }

    #[test]
    fn table_lists_every_result() {
        let table = render_table(&[result("alpha", 1_500), result("b", 2_000_000)]);
        assert!(table.lines().next().expect("header").starts_with("name "));
        assert!(table.contains("alpha") && table.contains("1.50 µs") && table.contains("2.00 ms"));
        assert_eq!(table.lines().count(), 3);
    }

    #[test]
    fn resident_memory_is_reported() {
        assert!(resident_bytes().is_some_and(|bytes| bytes > 0));
    }
}
