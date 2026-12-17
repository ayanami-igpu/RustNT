//! Entry point of the `rustnt` command-line tool.

use std::io::{self, Write};
use std::process::ExitCode;

use rustnt_cli::{run, CliError, USAGE};

fn main() -> ExitCode {
    rustnt_system::log::init_from_env();
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let result = run(std::env::args().skip(1), &mut out);
    let _ = out.flush();

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(CliError::Usage(message)) => {
            eprintln!("error: {message}\n\n{USAGE}");
            ExitCode::from(2)
        }
        Err(CliError::Failure(error)) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
