# Performance (Phase 5)

`rustnt-bench` (`perf/`) measures the desktop and app engines with generated,
deterministic data and compares runs against a saved baseline.

```sh
cargo run --release -p rustnt-bench -- --save baseline.toml          # record
cargo run --release -p rustnt-bench -- --compare baseline.toml       # check
cargo run --release -p rustnt-bench -- --compare baseline.toml --threshold 10
```

Exit status is 1 when a median is more than `--threshold` percent (default 20)
slower than the baseline, 2 on usage or file errors. `--quick` runs each
benchmark once (smoke test).

| Benchmark | Measures |
|---|---|
| `launcher.search_5000_apps` | Fuzzy search over 5000 applications |
| `shell.dock_layout_20_icons` | Dock magnification layout |
| `wm.overview_layout_100_windows` | Overview grid for 100 windows |
| `wm.snap_100_windows` | Snapping 100 windows |
| `theme.load_builtin_themes` | Parsing and validating the built-in themes |
| `terminal.feed_2000_lines` | Terminal parser and scrolling on 2000 colored lines |

The tool also prints the resident memory of the benchmark process.

## Limits

- Timings are machine-specific; keep baselines per machine, not in the
  repository. Shared CI machines are noisy, so use a generous threshold there.
- These are micro-benchmarks of the logic layer. Startup time, idle memory and
  frame times of the real desktop cannot be measured until a renderer exists.
- No profiling or optimization was needed yet: the slowest benchmark (search
  over 5000 applications, a few milliseconds) is the first candidate if
  keystroke latency becomes a problem (an index by prefix would help).
