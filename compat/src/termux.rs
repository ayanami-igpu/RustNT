//! Android support through Termux.
//!
//! AyanamiOS does not boot on Android. Two modes bring its userspace to a
//! phone or tablet:
//!
//! - **Mode A, [`Mode::TermuxNative`]:** command-line tools installed directly
//!   in Termux. No root, no desktop.
//! - **Mode B, [`Mode::ProotDistro`]:** a Debian userspace inside
//!   `proot-distro`, with a graphical session shown by Termux:X11.
//!
//! This module only plans: it produces steps and shell scripts that the user
//! runs inside Termux. Nothing here executes them.

use crate::shellquote;
use crate::CompatError;

/// Installation mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Mode A: Termux packages only.
    TermuxNative,
    /// Mode B: proot-distro Debian with Termux:X11.
    ProotDistro,
}

/// Interpreter line of scripts that run in Termux.
pub const TERMUX_SHEBANG: &str = "#!/data/data/com.termux/files/usr/bin/bash";

/// Returns true if the environment looks like Termux. `get` reads an
/// environment variable.
pub fn detect_termux(get: &dyn Fn(&str) -> Option<String>) -> bool {
    get("TERMUX_VERSION").is_some_and(|v| !v.is_empty())
        || get("PREFIX").is_some_and(|prefix| prefix.contains("com.termux"))
}

/// Maps `uname -m` to the Debian architecture name.
pub fn debian_arch(uname_machine: &str) -> Option<&'static str> {
    match uname_machine.trim() {
        "aarch64" | "arm64" | "armv8l" => Some("arm64"),
        "armv7l" | "armv8" | "arm" => Some("armhf"),
        "x86_64" | "amd64" => Some("amd64"),
        "i686" | "i386" | "x86" => Some("i386"),
        _ => None,
    }
}

/// One command of a setup plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// What the step does, in plain words.
    pub description: String,
    /// The command and its arguments.
    pub command: Vec<String>,
}

fn step(description: &str, words: &[&str]) -> Step {
    Step {
        description: description.to_string(),
        command: words.iter().map(|w| (*w).to_string()).collect(),
    }
}

/// Settings for [`plan_setup`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupOptions {
    /// Installation mode.
    pub mode: Mode,
    /// proot-distro distribution (Mode B only); `debian` for AyanamiOS.
    pub distro: String,
    /// Extra packages: Termux packages in Mode A, Debian packages in Mode B.
    pub packages: Vec<String>,
}

impl SetupOptions {
    /// Default options for a mode: the `debian` distribution and no extras.
    pub fn new(mode: Mode) -> Self {
        Self {
            mode,
            distro: "debian".to_string(),
            packages: Vec::new(),
        }
    }
}

/// Checks a package name: lowercase letters, digits and `+ - .`, starting
/// with a letter or digit.
pub fn validate_package(name: &str) -> Result<(), CompatError> {
    let mut chars = name.chars();
    let valid = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name.len() <= 100
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '+' | '-' | '.'));
    if valid {
        Ok(())
    } else {
        Err(CompatError::Invalid(format!("package name '{name}'")))
    }
}

/// Checks a distribution alias.
pub fn validate_distro(name: &str) -> Result<(), CompatError> {
    let valid = !name.is_empty()
        && name.len() <= 40
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_'));
    if valid {
        Ok(())
    } else {
        Err(CompatError::Invalid(format!("distribution name '{name}'")))
    }
}

/// Builds the list of commands for a setup.
pub fn plan_setup(options: &SetupOptions) -> Result<Vec<Step>, CompatError> {
    for package in &options.packages {
        validate_package(package)?;
    }
    let mut steps = vec![step(
        "Update the Termux package lists",
        &["pkg", "update", "-y"],
    )];
    match options.mode {
        Mode::TermuxNative => {
            if !options.packages.is_empty() {
                let mut command = vec!["pkg".to_string(), "install".to_string(), "-y".to_string()];
                command.extend(options.packages.iter().cloned());
                steps.push(Step {
                    description: "Install the requested Termux packages".to_string(),
                    command,
                });
            }
        }
        Mode::ProotDistro => {
            validate_distro(&options.distro)?;
            steps.push(step(
                "Enable the X11 package repository",
                &["pkg", "install", "-y", "x11-repo"],
            ));
            steps.push(step(
                "Install Termux:X11, proot-distro and PulseAudio",
                &[
                    "pkg",
                    "install",
                    "-y",
                    "termux-x11-nightly",
                    "proot-distro",
                    "pulseaudio",
                ],
            ));
            steps.push(Step {
                description: format!("Install the {} userspace", options.distro),
                command: vec![
                    "proot-distro".into(),
                    "install".into(),
                    options.distro.clone(),
                ],
            });
            let login = |extra: &[&str]| {
                let mut command = vec![
                    "proot-distro".to_string(),
                    "login".to_string(),
                    options.distro.clone(),
                    "--".to_string(),
                ];
                command.extend(extra.iter().map(|w| (*w).to_string()));
                command
            };
            steps.push(Step {
                description: "Update the package lists inside the distribution".to_string(),
                command: login(&["apt-get", "update"]),
            });
            if !options.packages.is_empty() {
                let mut extra = vec!["apt-get", "install", "-y"];
                extra.extend(options.packages.iter().map(String::as_str));
                steps.push(Step {
                    description: "Install the requested Debian packages".to_string(),
                    command: login(&extra),
                });
            }
        }
    }
    Ok(steps)
}

/// Renders a plan as a script for Termux. Every word is quoted.
pub fn render_script(steps: &[Step]) -> String {
    let mut script = format!("{TERMUX_SHEBANG}\nset -eu\n");
    for step in steps {
        script.push_str(&format!(
            "\n# {}\n{}\n",
            step.description,
            shellquote::join(&step.command)
        ));
    }
    script
}

/// Renders the script that starts a graphical program in Mode B: it starts
/// PulseAudio and Termux:X11, then runs `program` inside the distribution
/// with `DISPLAY` and `PULSE_SERVER` set.
pub fn x11_launcher_script(distro: &str, program: &[String]) -> Result<String, CompatError> {
    validate_distro(distro)?;
    if program.is_empty() {
        return Err(CompatError::Invalid("no program to start".to_string()));
    }
    let mut inside = vec![
        "env".to_string(),
        "DISPLAY=:0".to_string(),
        "PULSE_SERVER=127.0.0.1".to_string(),
    ];
    inside.extend(program.iter().cloned());
    let login = vec![
        "proot-distro".to_string(),
        "login".to_string(),
        distro.to_string(),
        "--shared-tmp".to_string(),
        "--".to_string(),
    ];
    let mut command = login;
    command.extend(inside);
    Ok(format!(
        "{TERMUX_SHEBANG}\nset -eu\n\n\
         # Sound server for the distribution (local connections only).\n\
         pulseaudio --start --exit-idle-time=-1 --load={}\n\n\
         # X server shown by the Termux:X11 app.\n\
         termux-x11 :0 &\n\
         sleep 2\n\n\
         {}\n",
        shellquote::quote("module-native-protocol-tcp auth-ip-acl=127.0.0.1 auth-anonymous=1"),
        shellquote::join(&command)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_termux_from_the_environment() {
        let env = |pairs: &'static [(&str, &str)]| {
            move |key: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| (*v).to_string())
            }
        };
        assert!(detect_termux(&env(&[("TERMUX_VERSION", "0.118.0")])));
        assert!(detect_termux(&env(&[(
            "PREFIX",
            "/data/data/com.termux/files/usr"
        )])));
        assert!(!detect_termux(&env(&[("PREFIX", "/usr")])));
        assert!(!detect_termux(&env(&[("TERMUX_VERSION", "")])));
        assert!(!detect_termux(&env(&[])));
    }

    #[test]
    fn maps_architectures_to_debian_names() {
        assert_eq!(debian_arch("aarch64\n"), Some("arm64"));
        assert_eq!(debian_arch("armv7l"), Some("armhf"));
        assert_eq!(debian_arch("x86_64"), Some("amd64"));
        assert_eq!(debian_arch("i686"), Some("i386"));
        assert_eq!(debian_arch("riscv64"), None);
    }

    #[test]
    fn mode_a_installs_termux_packages_only() {
        let mut options = SetupOptions::new(Mode::TermuxNative);
        assert_eq!(plan_setup(&options).expect("plan").len(), 1);
        options.packages = vec!["git".into(), "openssh".into()];
        let steps = plan_setup(&options).expect("plan");
        assert_eq!(steps.len(), 2);
        assert_eq!(
            steps[1].command,
            vec!["pkg", "install", "-y", "git", "openssh"]
        );
    }

    #[test]
    fn mode_b_sets_up_proot_distro_and_x11() {
        let mut options = SetupOptions::new(Mode::ProotDistro);
        options.packages = vec!["xfce4".into(), "libstdc++6".into()];
        let steps = plan_setup(&options).expect("plan");
        let commands: Vec<String> = steps.iter().map(|s| s.command.join(" ")).collect();
        assert_eq!(commands[0], "pkg update -y");
        assert!(commands.contains(&"pkg install -y x11-repo".to_string()));
        assert!(commands
            .iter()
            .any(|c| c.contains("termux-x11-nightly proot-distro pulseaudio")));
        assert!(commands.contains(&"proot-distro install debian".to_string()));
        assert!(commands.contains(&"proot-distro login debian -- apt-get update".to_string()));
        assert_eq!(
            commands.last().map(String::as_str),
            Some("proot-distro login debian -- apt-get install -y xfce4 libstdc++6")
        );
    }

    #[test]
    fn names_are_validated_against_injection() {
        for bad in ["", "Git", "a b", "a;rm", "-rf", "$(x)", "a'b"] {
            assert!(validate_package(bad).is_err(), "{bad:?}");
        }
        for bad in ["", "Debian", "a b", "../x", "-x"] {
            assert!(validate_distro(bad).is_err(), "{bad:?}");
        }
        let mut options = SetupOptions::new(Mode::TermuxNative);
        options.packages = vec!["git; rm -rf ~".into()];
        assert!(plan_setup(&options).is_err());
        let mut options = SetupOptions::new(Mode::ProotDistro);
        options.distro = "x y".into();
        assert!(plan_setup(&options).is_err());
    }

    #[test]
    fn scripts_are_quoted_and_strict() {
        let steps = plan_setup(&SetupOptions::new(Mode::TermuxNative)).expect("plan");
        let script = render_script(&steps);
        assert!(script.starts_with("#!/data/data/com.termux/files/usr/bin/bash\nset -eu\n"));
        assert!(script.contains("# Update the Termux package lists\npkg update -y\n"));

        let launcher = x11_launcher_script(
            "debian",
            &[
                "firefox-esr".to_string(),
                "--new-window".to_string(),
                "my page; rm -rf ~".to_string(),
            ],
        )
        .expect("launcher");
        assert!(launcher.contains("termux-x11 :0 &"));
        assert!(launcher.contains(
            "proot-distro login debian --shared-tmp -- env DISPLAY=:0 PULSE_SERVER=127.0.0.1 firefox-esr --new-window 'my page; rm -rf ~'"
        ));
        assert!(launcher.contains(
            "--load='module-native-protocol-tcp auth-ip-acl=127.0.0.1 auth-anonymous=1'"
        ));
        assert!(x11_launcher_script("debian", &[]).is_err());
        assert!(x11_launcher_script("De bian", &["x".to_string()]).is_err());
    }
}
