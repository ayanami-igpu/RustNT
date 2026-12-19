//! The benchmarks of the desktop and app engines.
//!
//! Each benchmark uses generated, deterministic data so runs are comparable.

use rustnt_launcher::{AppEntry, FileIndex, SearchIndex};
use rustnt_shell::dock::dock_layout;
use rustnt_terminal::Terminal;
use rustnt_theme::ThemeManager;
use rustnt_wm::{Rect, SnapZone, WindowManager};

use crate::{bench, BenchResult};

/// How much work each benchmark does.
#[derive(Debug, Clone, Copy)]
pub struct Profile {
    /// Unmeasured runs before measuring.
    pub warmup: usize,
    /// Measured runs.
    pub samples: usize,
}

impl Profile {
    /// Enough runs for stable numbers.
    pub const FULL: Profile = Profile {
        warmup: 5,
        samples: 50,
    };
    /// A single pass, for smoke tests.
    pub const QUICK: Profile = Profile {
        warmup: 0,
        samples: 1,
    };
}

fn generated_apps(count: usize) -> Vec<AppEntry> {
    (0..count)
        .map(|n| AppEntry {
            id: format!("org.example.app{n}"),
            name: format!("Example Application {n}"),
            comment: "Generated entry".to_string(),
            exec: vec![format!("app{n}")],
            icon: None,
            categories: vec![["Utility", "Office", "Network", "Game"][n % 4].to_string()],
            keywords: vec![format!("keyword{}", n % 50)],
            terminal: false,
        })
        .collect()
}

fn terminal_output(lines: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for n in 0..lines {
        out.extend_from_slice(
            format!("\x1b[32mline {n}\x1b[0m: the quick brown fox jumps over the lazy dog\r\n")
                .as_bytes(),
        );
    }
    out
}

/// Runs every benchmark.
pub fn run_all(profile: Profile) -> Vec<BenchResult> {
    let Profile { warmup, samples } = profile;
    let mut results = Vec::new();

    let index = SearchIndex::new(generated_apps(5_000), FileIndex::default());
    results.push(bench("launcher.search_5000_apps", warmup, samples, || {
        index.search("exmp appl 42", 20)
    }));

    results.push(bench("shell.dock_layout_20_icons", warmup, samples, || {
        dock_layout(20, 48.0, 8.0, Some(300.0), 1.8)
    }));

    let mut manager = WindowManager::new(
        Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        },
        4,
    );
    let ids: Vec<_> = (0..100)
        .map(|n| {
            manager.open(
                &format!("window {n}"),
                "bench",
                Rect {
                    x: n * 7,
                    y: n * 5,
                    width: 800,
                    height: 600,
                },
            )
        })
        .collect();
    let area = Rect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };
    results.push(bench(
        "wm.overview_layout_100_windows",
        warmup,
        samples,
        || manager.overview_layout(0, &area).map(|layout| layout.len()),
    ));
    results.push(bench("wm.snap_100_windows", warmup, samples, || {
        for id in &ids {
            let _ = manager.snap(*id, SnapZone::Left);
        }
    }));

    results.push(bench("theme.load_builtin_themes", warmup, samples, || {
        ThemeManager::new().map(|manager| manager.names().len())
    }));

    let output = terminal_output(2_000);
    results.push(bench("terminal.feed_2000_lines", warmup, samples, || {
        let mut terminal = Terminal::new(120, 40, 10_000);
        terminal.feed(&output);
        terminal.scrollback_len()
    }));

    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_benchmark_runs_and_has_a_unique_name() {
        let results = run_all(Profile::QUICK);
        assert_eq!(results.len(), 6);
        let mut names: Vec<&str> = results.iter().map(|r| r.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), results.len());
        assert!(results.iter().all(|r| r.stats.samples == 1));
    }

    #[test]
    fn benchmark_workloads_do_real_work() {
        let index = SearchIndex::new(generated_apps(500), FileIndex::default());
        assert!(!index.search("exmp appl 42", 20).is_empty());
        let mut terminal = Terminal::new(120, 40, 10_000);
        terminal.feed(&terminal_output(100));
        assert!(terminal.scrollback_len() > 0);
    }
}

#[cfg(test)]
mod workload_checks {
    use super::*;

    #[test]
    fn overview_benchmark_lays_out_every_window() {
        let mut manager = WindowManager::new(
            Rect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
            4,
        );
        for n in 0..100 {
            manager.open(
                "w",
                "bench",
                Rect {
                    x: n,
                    y: n,
                    width: 800,
                    height: 600,
                },
            );
        }
        let area = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let layout = manager.overview_layout(0, &area).expect("layout");
        assert_eq!(layout.len(), 100);
    }
}
