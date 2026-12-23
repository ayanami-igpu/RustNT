//! Command implementations for the `rustnt` tool.
//!
//! [`run`] takes the arguments (without the program name) and writes to any
//! `Write`, so every command can be tested without spawning a process.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::fs;
use std::io::Write;

use rustnt_identity::Identity;
use rustnt_memory::format_bytes;
use rustnt_pkg::{resolve, Dependency, Index};
use rustnt_process::{sort_by_resident_desc, ProcFs};
use rustnt_security::integrity::verify_file_sha256;
use rustnt_services::{start_order, ServiceDefinition};
use rustnt_system::{format_uptime, SystemInfo};

/// Help text shown by `rustnt help` and after usage errors.
pub const USAGE: &str = "\
Usage: rustnt <command> [arguments]

Commands:
  identity                          Show the OS identity and unresolved placeholders
  sysinfo                           Show kernel, CPU, memory and uptime
  ps [COUNT]                        List the COUNT largest processes by memory (default 10)
  services order <DIR>              Print the start order of the *.service files in DIR
  pkg search <INDEX> <QUERY>        Search a repository index file
  pkg resolve <INDEX> <ARCH> <DEP>...
                                    Resolve dependencies, e.g. \"notes\" or \"lib >=1.0.0\"
  pkg verify <FILE> <SHA256>        Verify a file against a SHA-256 digest
  nt info <EXE>                     Analyse a Windows executable (machine, subsystem, imports)
  nt plan <EXE> [ARG]...            Build a sandboxed execution plan for a Windows executable
  help                              Show this text";

/// Why a command failed.
#[derive(Debug)]
pub enum CliError {
    /// The command line was wrong; the usage text should be shown.
    Usage(String),
    /// The command was valid but failed.
    Failure(Box<dyn Error>),
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(message) => f.write_str(message),
            Self::Failure(error) => write!(f, "{error}"),
        }
    }
}

// `CliError` intentionally does not implement `Error`, which keeps this
// blanket conversion legal and lets `?` work on any library error.
impl<E: Error + 'static> From<E> for CliError {
    fn from(error: E) -> Self {
        Self::Failure(Box::new(error))
    }
}

fn usage(message: impl Into<String>) -> CliError {
    CliError::Usage(message.into())
}

fn failure(message: String) -> CliError {
    CliError::Failure(message.into())
}

/// Runs one command.
pub fn run<I>(args: I, out: &mut dyn Write) -> Result<(), CliError>
where
    I: IntoIterator<Item = String>,
{
    let args: Vec<String> = args.into_iter().collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();

    match words.as_slice() {
        [] | ["help"] | ["--help"] | ["-h"] => Ok(writeln!(out, "{USAGE}")?),
        ["identity"] => identity(out),
        ["sysinfo"] => sysinfo(out),
        ["ps"] => processes(out, 10),
        ["ps", count] => {
            let count = count
                .parse::<usize>()
                .map_err(|_| usage(format!("COUNT must be a number, got '{count}'")))?;
            processes(out, count)
        }
        ["services", "order", dir] => services_order(out, dir),
        ["pkg", "search", index, query] => pkg_search(out, index, query),
        ["pkg", "resolve", index, architecture, requests @ ..] if !requests.is_empty() => {
            pkg_resolve(out, index, architecture, requests)
        }
        ["pkg", "verify", file, digest] => pkg_verify(out, file, digest),
        ["nt", "info", exe] => nt_info(out, exe),
        ["nt", "plan", exe, args @ ..] => nt_plan(out, exe, args),
        [command, ..] => Err(usage(format!("unknown or incomplete command '{command}'"))),
    }
}

/// Reads a full executable file (PE parsing needs the complete image).
fn read_binary(path: &str) -> Result<Vec<u8>, CliError> {
    fs::read(path).map_err(|error| failure(format!("cannot read {path}: {error}")))
}

fn nt_info(out: &mut dyn Write, exe: &str) -> Result<(), CliError> {
    let data = read_binary(exe)?;
    let image = rustnt_nt::pe::PeImage::parse(&data)
        .map_err(|error| failure(format!("cannot parse {exe}: {error}")))?;
    let libraries = image
        .parse_imports()
        .unwrap_or_default()
        .into_iter()
        .map(|descriptor| descriptor.name)
        .collect::<Vec<_>>();
    let symbol_count = image
        .parse_imports()
        .unwrap_or_default()
        .iter()
        .map(|descriptor| descriptor.symbols.len())
        .sum::<usize>();
    writeln!(out, "Image:            {exe}")?;
    writeln!(out, "Machine:          {:?}", image.file_header.machine)?;
    writeln!(
        out,
        "Subsystem:        {:?}",
        image.optional_header.subsystem
    )?;
    writeln!(
        out,
        "Format:           {}",
        if image.optional_header.is_pe32_plus {
            "PE32+"
        } else {
            "PE32"
        }
    )?;
    writeln!(out, "DLL:              {}", image.file_header.is_dll())?;
    writeln!(
        out,
        "Entry point RVA:  {:#x}",
        image.optional_header.address_of_entry_point
    )?;
    writeln!(
        out,
        "Image base:       {:#x}",
        image.optional_header.image_base
    )?;
    writeln!(
        out,
        "Size of image:    {:#x}",
        image.optional_header.size_of_image
    )?;
    writeln!(
        out,
        "Checksum:         {}",
        if image.checksum_matches() {
            "ok"
        } else {
            "MISMATCH"
        }
    )?;
    writeln!(
        out,
        "Native capable:   {}",
        rustnt_nt::loader::machine_supported_natively(image.file_header.machine)
            && !libraries.is_empty()
    )?;
    writeln!(
        out,
        "Imported DLLs:    {}",
        if libraries.is_empty() {
            "(none)".to_owned()
        } else {
            libraries.join(", ")
        }
    )?;
    writeln!(out, "Imported symbols: {symbol_count}")?;
    Ok(())
}

fn nt_plan(out: &mut dyn Write, exe: &str, args: &[&str]) -> Result<(), CliError> {
    let data = read_binary(exe)?;
    let image = rustnt_nt::pe::PeImage::parse(&data)
        .map_err(|error| failure(format!("cannot parse {exe}: {error}")))?;
    // Plan against the current directory as the prefix root and the
    // image itself as C:\<name>.
    let prefix_root =
        std::env::current_dir().map_err(|error| failure(format!("cannot resolve cwd: {error}")))?;
    let mut planner = rustnt_nt::exec::ExecPlanner::new(&prefix_root, &prefix_root.join("system"));
    // Discover a Wine binary so plans can fall back to the Wine backend.
    let dirs = rustnt_compat::runner::path_dirs();
    let wine =
        rustnt_compat::runner::find_wine(&dirs).unwrap_or_else(|| std::path::PathBuf::from("wine"));
    planner.with_wine(wine);
    let file_name = std::path::Path::new(exe)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("app.exe")
        .to_owned();
    let nt_path = format!(r"\??\C:\{file_name}");
    let arguments: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let plan = planner
        .plan(
            &image,
            &nt_path,
            arguments,
            &rustnt_nt::loader::EmptyProvider,
        )
        .map_err(|error| failure(format!("cannot plan {exe}: {error}")))?;
    writeln!(out, "Image:       {exe}")?;
    writeln!(out, "NT path:     {}", plan.nt_path)?;
    writeln!(out, "Linux path:  {}", plan.linux_path.display())?;
    writeln!(out, "Backend:     {}", plan.backend.name())?;
    writeln!(out, "Machine:     {:?}", plan.analysis.machine)?;
    writeln!(
        out,
        "Sandbox:     {} rules, network {}",
        plan.sandbox.rules.len(),
        if plan.sandbox.allow_network {
            "allowed"
        } else {
            "blocked"
        }
    )?;
    writeln!(out, "Command:     {}", plan.argv.join(" "))?;
    for (key, value) in &plan.environment {
        writeln!(out, "Env:         {key}={value}")?;
    }
    Ok(())
}

fn read_file(path: &str) -> Result<String, CliError> {
    fs::read_to_string(path).map_err(|error| failure(format!("cannot read {path}: {error}")))
}

fn identity(out: &mut dyn Write) -> Result<(), CliError> {
    let identity = Identity::embedded()?;
    writeln!(out, "Name:       {}", identity.name)?;
    writeln!(out, "Codename:   {}", identity.codename)?;
    writeln!(out, "Developer:  {}", identity.developer_url)?;
    writeln!(out, "Version:    {}", identity.version)?;
    let unresolved = identity.unresolved_placeholders();
    if unresolved.is_empty() {
        writeln!(out, "Placeholders: none")?;
    } else {
        writeln!(out, "Unresolved placeholders: {}", unresolved.join(", "))?;
    }
    Ok(())
}

fn sysinfo(out: &mut dyn Write) -> Result<(), CliError> {
    let info = SystemInfo::collect()?;
    let memory = &info.memory;
    writeln!(out, "Host:    {}", info.hostname)?;
    writeln!(
        out,
        "System:  {}",
        info.os_pretty_name.as_deref().unwrap_or("unknown")
    )?;
    writeln!(out, "Kernel:  {}", info.kernel_release)?;
    writeln!(
        out,
        "CPU:     {} ({} logical)",
        info.cpu_model.as_deref().unwrap_or("unknown"),
        info.cpu_count
    )?;
    writeln!(
        out,
        "Load:    {:.2} {:.2} {:.2}",
        info.load_average[0], info.load_average[1], info.load_average[2]
    )?;
    writeln!(
        out,
        "Memory:  {} used of {} ({:.0}%)",
        format_bytes(memory.used_bytes()),
        format_bytes(memory.total_bytes),
        memory.usage_ratio() * 100.0
    )?;
    writeln!(out, "Uptime:  {}", format_uptime(info.uptime_secs))?;
    Ok(())
}

fn processes(out: &mut dyn Write, count: usize) -> Result<(), CliError> {
    let mut list = ProcFs::new().list()?;
    sort_by_resident_desc(&mut list);
    writeln!(out, "{:>7}  {:<12} {:>10}  NAME", "PID", "STATE", "MEMORY")?;
    for process in list.iter().take(count) {
        writeln!(
            out,
            "{:>7}  {:<12} {:>10}  {}",
            process.pid,
            process.state.label(),
            format_bytes(process.resident_bytes),
            process.name
        )?;
    }
    Ok(())
}

fn services_order(out: &mut dyn Write, dir: &str) -> Result<(), CliError> {
    let definitions = ServiceDefinition::load_dir(dir)?;
    for (position, name) in start_order(&definitions)?.iter().enumerate() {
        writeln!(out, "{:>3}. {name}", position + 1)?;
    }
    Ok(())
}

fn pkg_search(out: &mut dyn Write, index_path: &str, query: &str) -> Result<(), CliError> {
    let index = Index::parse(&read_file(index_path)?)?;
    let results = index.search(query);
    if results.is_empty() {
        writeln!(out, "No packages match '{query}'.")?;
    }
    for entry in results {
        writeln!(
            out,
            "{} {} - {}",
            entry.name, entry.version, entry.description
        )?;
    }
    Ok(())
}

fn pkg_resolve(
    out: &mut dyn Write,
    index_path: &str,
    architecture: &str,
    requests: &[&str],
) -> Result<(), CliError> {
    let index = Index::parse(&read_file(index_path)?)?;
    let requests = requests
        .iter()
        .map(|text| text.parse::<Dependency>())
        .collect::<Result<Vec<_>, _>>()?;
    let plan = resolve(&index, &requests, architecture, &BTreeMap::new())?;
    for entry in plan {
        writeln!(
            out,
            "{} {} ({})",
            entry.name,
            entry.version,
            format_bytes(entry.size)
        )?;
    }
    Ok(())
}

fn pkg_verify(out: &mut dyn Write, file: &str, digest: &str) -> Result<(), CliError> {
    verify_file_sha256(file, digest)?;
    writeln!(out, "OK: {file} matches the given SHA-256 digest")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_testutil::TempDir;

    const ABC_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn run_text(args: &[&str]) -> Result<String, CliError> {
        let mut buffer = Vec::new();
        run(args.iter().map(|arg| arg.to_string()), &mut buffer)?;
        Ok(String::from_utf8(buffer).expect("output is UTF-8"))
    }

    fn index_text() -> String {
        format!(
            "[app@1.0.0]\ndescription = \"Demo app\"\nchecksum = \"{ABC_SHA256}\"\nsize = 2048\ndepends = [\"lib >=1.0.0\"]\n\n\
             [lib@1.2.0]\ndescription = \"Demo library\"\nchecksum = \"{ABC_SHA256}\"\nsize = 1024\n"
        )
    }

    #[test]
    fn help_lists_commands() {
        for args in [&[][..], &["help"][..], &["--help"][..]] {
            assert!(run_text(args)
                .expect("help works")
                .contains("rustnt <command>"));
        }
    }

    #[test]
    fn unknown_commands_are_usage_errors() {
        assert!(matches!(run_text(&["frobnicate"]), Err(CliError::Usage(_))));
        assert!(matches!(run_text(&["pkg"]), Err(CliError::Usage(_))));
        assert!(matches!(run_text(&["ps", "many"]), Err(CliError::Usage(_))));
        assert!(matches!(
            run_text(&["pkg", "resolve", "index", "x86_64"]),
            Err(CliError::Usage(_))
        ));
    }

    #[test]
    fn identity_shows_the_given_identity_and_placeholders() {
        let text = run_text(&["identity"]).expect("identity works");
        assert!(text.contains("AyanamiOS (RustNT)"));
        assert!(text.contains("https://github.com/ayanami-igpu"));
        assert!(text.contains("package.extension"));
    }

    #[test]
    fn package_commands_work_on_an_index_file() {
        let dir = TempDir::new("rustnt-cli").expect("temp dir");
        let index = dir.write("index.toml", &index_text()).expect("write index");
        let index = index.to_str().expect("UTF-8 path");

        let found = run_text(&["pkg", "search", index, "demo"]).expect("search");
        assert!(found.contains("app 1.0.0 - Demo app"));
        assert!(found.contains("lib 1.2.0 - Demo library"));
        assert!(run_text(&["pkg", "search", index, "zzz"])
            .expect("search")
            .contains("No packages"));

        let plan = run_text(&["pkg", "resolve", index, "x86_64", "app"]).expect("resolve");
        let lines: Vec<&str> = plan.lines().collect();
        assert_eq!(lines, vec!["lib 1.2.0 (1.0 KiB)", "app 1.0.0 (2.0 KiB)"]);

        assert!(run_text(&["pkg", "resolve", index, "x86_64", "ghost"]).is_err());
        assert!(run_text(&["pkg", "search", "/nonexistent/index", "x"]).is_err());
    }

    #[test]
    fn verify_accepts_matching_and_rejects_wrong_digests() {
        let dir = TempDir::new("rustnt-cli-verify").expect("temp dir");
        let file = dir.write("data.bin", "abc").expect("write");
        let file = file.to_str().expect("UTF-8 path");

        assert!(run_text(&["pkg", "verify", file, ABC_SHA256])
            .expect("verify")
            .starts_with("OK"));
        let wrong = "0".repeat(64);
        assert!(run_text(&["pkg", "verify", file, &wrong]).is_err());
    }

    #[test]
    fn services_order_reads_definition_files() {
        let dir = TempDir::new("rustnt-cli-services").expect("temp dir");
        dir.write(
            "desktop.service",
            "[service]\nname = \"desktop\"\nexec = \"/bin/true\"\n[dependencies]\nrequires = [\"display\"]\n",
        )
        .expect("write desktop");
        dir.write(
            "display.service",
            "[service]\nname = \"display\"\nexec = \"/bin/true\"\n",
        )
        .expect("write display");

        let text = run_text(&[
            "services",
            "order",
            dir.path().to_str().expect("UTF-8 path"),
        ])
        .expect("order");
        assert_eq!(
            text.lines().collect::<Vec<_>>(),
            vec!["  1. display", "  2. desktop"]
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn system_commands_work_on_linux() {
        assert!(run_text(&["sysinfo"]).expect("sysinfo").contains("Kernel:"));
        let list = run_text(&["ps", "3"]).expect("ps");
        assert!(list.lines().count() <= 4, "header plus at most 3 rows");
        assert!(list.starts_with("    PID"));
    }
}
