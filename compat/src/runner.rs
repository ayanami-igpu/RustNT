//! Finding Wine and building launch commands.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::prefix::Prefix;
use crate::shellquote;
use crate::CompatError;

/// Looks for the first executable file named in `names` inside `dirs`
/// (names are tried in order within each directory).
pub fn find_in_dirs(names: &[&str], dirs: &[PathBuf]) -> Option<PathBuf> {
    for dir in dirs {
        for name in names {
            let candidate = dir.join(name);
            let executable = std::fs::metadata(&candidate)
                .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
                .unwrap_or(false);
            if executable {
                return Some(candidate);
            }
        }
    }
    None
}

/// The directories in `$PATH`.
pub fn path_dirs() -> Vec<PathBuf> {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).collect())
        .unwrap_or_default()
}

/// Finds Wine (`wine64` before `wine`) in the given directories.
pub fn find_wine(dirs: &[PathBuf]) -> Option<PathBuf> {
    find_in_dirs(&["wine64", "wine"], dirs)
}

/// Parses the output of `wine --version`, for example `wine-9.0 (Staging)`,
/// into `(major, minor)`. Development releases such as `wine-9.22` work too.
pub fn parse_wine_version(output: &str) -> Option<(u32, u32)> {
    let rest = output.trim().strip_prefix("wine-")?;
    let version = rest.split_whitespace().next()?;
    let mut parts = version.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts
        .next()?
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()?;
    Some((major, minor))
}

/// A fully specified process to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchCommand {
    /// Program to execute.
    pub program: PathBuf,
    /// Arguments.
    pub args: Vec<String>,
    /// Extra environment variables.
    pub env: Vec<(String, String)>,
}

impl LaunchCommand {
    /// Runs `exe` with Wine in `prefix`.
    pub fn wine(wine: &Path, prefix: &Prefix, exe: &Path, args: &[String]) -> Self {
        let mut all = vec![exe.display().to_string()];
        all.extend(args.iter().cloned());
        Self {
            program: wine.to_path_buf(),
            args: all,
            env: prefix.launch_env(),
        }
    }

    /// Runs `exe` with a Proton installation. `proton` is the `proton`
    /// script, `steam_root` the Steam client directory.
    pub fn proton(
        proton: &Path,
        steam_root: &Path,
        prefix: &Prefix,
        exe: &Path,
        args: &[String],
    ) -> Self {
        let mut all = vec!["run".to_string(), exe.display().to_string()];
        all.extend(args.iter().cloned());
        let mut env = vec![
            (
                "STEAM_COMPAT_DATA_PATH".to_string(),
                prefix.path.display().to_string(),
            ),
            (
                "STEAM_COMPAT_CLIENT_INSTALL_PATH".to_string(),
                steam_root.display().to_string(),
            ),
        ];
        if !prefix.spec.esync {
            env.push(("PROTON_NO_ESYNC".to_string(), "1".to_string()));
        }
        Self {
            program: proton.to_path_buf(),
            args: all,
            env,
        }
    }

    /// The command as a shell line, for display and logs.
    pub fn to_shell_line(&self) -> String {
        let mut words: Vec<String> = self
            .env
            .iter()
            .map(|(key, value)| format!("{key}={}", shellquote::quote(value)))
            .collect();
        words.push(shellquote::quote(&self.program.display().to_string()));
        words.extend(self.args.iter().map(|arg| shellquote::quote(arg)));
        words.join(" ")
    }

    /// Converts to a [`std::process::Command`] without running it.
    pub fn to_command(&self) -> std::process::Command {
        let mut command = std::process::Command::new(&self.program);
        command.args(&self.args);
        command.envs(self.env.iter().map(|(k, v)| (k, v)));
        command
    }
}

/// Builds the winetricks command line that installs `verbs` into a prefix.
///
/// Verbs must look like winetricks verbs (letters, digits, `_`, `-`, `.`);
/// anything else is rejected so a data file cannot inject options.
pub fn winetricks_command(
    winetricks: &Path,
    prefix: &Prefix,
    verbs: &[String],
) -> Result<LaunchCommand, CompatError> {
    for verb in verbs {
        let valid = !verb.is_empty()
            && !verb.starts_with('-')
            && verb
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
        if !valid {
            return Err(CompatError::Invalid(format!("winetricks verb '{verb}'")));
        }
    }
    let mut args = vec!["--unattended".to_string()];
    args.extend(verbs.iter().cloned());
    Ok(LaunchCommand {
        program: winetricks.to_path_buf(),
        args,
        env: prefix.launch_env(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefix::PrefixSpec;
    use rustnt_testutil::TempDir;

    fn prefix() -> Prefix {
        Prefix {
            spec: PrefixSpec::new("p"),
            path: PathBuf::from("/data/my prefix"),
        }
    }

    fn make_executable(dir: &TempDir, name: &str, executable: bool) {
        let path = dir.write(name, "#!/bin/sh\n").expect("write");
        let mode = if executable { 0o755 } else { 0o644 };
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("chmod");
    }

    #[test]
    fn finds_executables_in_order() {
        let first = TempDir::new("run-a").expect("tempdir");
        let second = TempDir::new("run-b").expect("tempdir");
        make_executable(&first, "wine", false);
        make_executable(&second, "wine", true);
        make_executable(&second, "wine64", true);
        let dirs = [first.path().to_path_buf(), second.path().to_path_buf()];
        assert_eq!(find_wine(&dirs), Some(second.path().join("wine64")));
        assert_eq!(find_in_dirs(&["nothing"], &dirs), None);
        assert_eq!(find_wine(&[]), None);
    }

    #[test]
    fn parses_wine_versions() {
        assert_eq!(parse_wine_version("wine-9.0 (Staging)\n"), Some((9, 0)));
        assert_eq!(parse_wine_version("wine-9.22"), Some((9, 22)));
        assert_eq!(parse_wine_version("wine-10.0-rc1"), Some((10, 0)));
        assert_eq!(parse_wine_version("proton-9"), None);
        assert_eq!(parse_wine_version(""), None);
        assert_eq!(parse_wine_version("wine-x.y"), None);
    }

    #[test]
    fn wine_launch_uses_the_prefix_environment() {
        let command = LaunchCommand::wine(
            Path::new("/usr/bin/wine64"),
            &prefix(),
            Path::new("C:\\Games\\a b.exe"),
            &["-windowed".to_string()],
        );
        assert_eq!(command.args, vec!["C:\\Games\\a b.exe", "-windowed"]);
        assert!(command
            .env
            .contains(&("WINEPREFIX".to_string(), "/data/my prefix".to_string())));
        let line = command.to_shell_line();
        assert!(line.contains("WINEPREFIX='/data/my prefix'"));
        assert!(line.contains("/usr/bin/wine64 'C:\\Games\\a b.exe' -windowed"));
    }

    #[test]
    fn proton_launch_sets_compat_paths() {
        let mut p = prefix();
        p.spec.esync = false;
        let command = LaunchCommand::proton(
            Path::new("/opt/proton/proton"),
            Path::new("/home/u/.steam/steam"),
            &p,
            Path::new("/games/x.exe"),
            &[],
        );
        assert_eq!(command.args, vec!["run", "/games/x.exe"]);
        assert!(command.env.contains(&(
            "STEAM_COMPAT_DATA_PATH".to_string(),
            "/data/my prefix".to_string()
        )));
        assert!(command
            .env
            .contains(&("PROTON_NO_ESYNC".to_string(), "1".to_string())));
        assert_eq!(command.to_command().get_program(), "/opt/proton/proton");
    }

    #[test]
    fn winetricks_verbs_are_validated() {
        let ok = winetricks_command(
            Path::new("/usr/bin/winetricks"),
            &prefix(),
            &[
                "corefonts".to_string(),
                "vcrun2019".to_string(),
                "dotnet48".to_string(),
            ],
        )
        .expect("valid");
        assert_eq!(
            ok.args,
            vec!["--unattended", "corefonts", "vcrun2019", "dotnet48"]
        );
        for bad in ["--self-update", "a b", "x;rm", ""] {
            assert!(
                winetricks_command(Path::new("w"), &prefix(), &[bad.to_string()]).is_err(),
                "{bad:?}"
            );
        }
    }
}
