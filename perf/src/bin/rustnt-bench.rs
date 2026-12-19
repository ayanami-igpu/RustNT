//! Runs the benchmark suite.
//!
//! ```text
//! rustnt-bench [--quick] [--save FILE] [--compare FILE] [--threshold PERCENT]
//! ```
//!
//! Exit status: 0 on success, 1 when `--compare` finds a regression, 2 on a
//! usage or file error.

use std::process::ExitCode;

use rustnt_bench::suite::{run_all, Profile};
use rustnt_bench::{find_regressions, format_nanos, render_table, resident_bytes, Baseline};

struct Options {
    quick: bool,
    save: Option<String>,
    compare: Option<String>,
    threshold: f64,
}

fn parse_args(args: &[String]) -> Result<Options, String> {
    let mut options = Options {
        quick: false,
        save: None,
        compare: None,
        threshold: 20.0,
    };
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let mut value = |name: &str| {
            iter.next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match arg.as_str() {
            "--quick" => options.quick = true,
            "--save" => options.save = Some(value("--save")?),
            "--compare" => options.compare = Some(value("--compare")?),
            "--threshold" => {
                let text = value("--threshold")?;
                options.threshold = text
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite() && *v >= 0.0)
                    .ok_or_else(|| format!("invalid threshold '{text}'"))?;
            }
            other => return Err(format!("unknown option '{other}'")),
        }
    }
    Ok(options)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = match parse_args(&args) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("error: {message}");
            eprintln!("usage: rustnt-bench [--quick] [--save FILE] [--compare FILE] [--threshold PERCENT]");
            return ExitCode::from(2);
        }
    };

    let results = run_all(if options.quick {
        Profile::QUICK
    } else {
        Profile::FULL
    });
    print!("{}", render_table(&results));
    if let Some(bytes) = resident_bytes() {
        println!(
            "\nresident memory: {:.1} MiB",
            bytes as f64 / (1024.0 * 1024.0)
        );
    }

    if let Some(path) = &options.save {
        if let Err(error) = std::fs::write(path, Baseline::from_results(&results).render()) {
            eprintln!("error: cannot write '{path}': {error}");
            return ExitCode::from(2);
        }
        println!("baseline saved to {path}");
    }

    if let Some(path) = &options.compare {
        let baseline = match std::fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|text| Baseline::parse(&text).map_err(|e| e.to_string()))
        {
            Ok(baseline) => baseline,
            Err(message) => {
                eprintln!("error: cannot read baseline '{path}': {message}");
                return ExitCode::from(2);
            }
        };
        let regressions = find_regressions(&results, &baseline, options.threshold);
        if regressions.is_empty() {
            println!("no regressions above {}%", options.threshold);
        } else {
            for r in &regressions {
                eprintln!(
                    "regression: {} is {:.1}% slower ({} -> {})",
                    r.name,
                    r.slower_by_percent,
                    format_nanos(r.baseline),
                    format_nanos(r.current)
                );
            }
            return ExitCode::from(1);
        }
    }
    ExitCode::SUCCESS
}
