//! Sandbox profiles and their translation to bubblewrap arguments.
//!
//! This module only *describes* a sandbox and renders the command-line
//! arguments for [bubblewrap](https://github.com/containers/bubblewrap).
//! Launching an application inside it is the job of the application runtime.
//! bubblewrap needs unprivileged user namespaces and does not work under proot.

use std::path::{Component, Path, PathBuf};

use crate::error::SecurityError;
use crate::permissions::{Capability, PermissionSet};

/// How a path is exposed inside the sandbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessMode {
    /// Visible but not writable.
    ReadOnly,
    /// Visible and writable.
    ReadWrite,
}

/// One path made visible inside the sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathRule {
    /// Absolute host path, mapped to the same path inside the sandbox.
    pub path: PathBuf,
    /// Access mode.
    pub mode: AccessMode,
}

/// A deny-by-default sandbox description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxProfile {
    /// Paths exposed to the application.
    pub rules: Vec<PathRule>,
    /// Whether the network namespace is shared with the host.
    pub allow_network: bool,
    /// Whether `/tmp` is a private tmpfs.
    pub private_tmp: bool,
}

impl SandboxProfile {
    /// System directories needed to run ordinary programs, read-only, no network.
    pub fn minimal() -> Self {
        let read_only = [
            "/usr",
            "/bin",
            "/sbin",
            "/lib",
            "/lib64",
            "/etc/ssl",
            "/etc/fonts",
        ];
        Self {
            rules: read_only
                .iter()
                .map(|path| PathRule {
                    path: PathBuf::from(path),
                    mode: AccessMode::ReadOnly,
                })
                .collect(),
            allow_network: false,
            private_tmp: true,
        }
    }

    /// Builds a profile from the capabilities the user granted.
    ///
    /// Camera, microphone, USB and Bluetooth access need device nodes or a
    /// portal service and are not mapped here yet.
    pub fn for_app(granted: &PermissionSet, app_data_dir: &Path, home_dir: &Path) -> Self {
        let mut profile = Self::minimal();
        profile.rules.push(PathRule {
            path: app_data_dir.to_path_buf(),
            mode: AccessMode::ReadWrite,
        });
        profile.allow_network = granted.contains(Capability::Network);
        if granted.contains(Capability::HomeFiles) {
            profile.rules.push(PathRule {
                path: home_dir.to_path_buf(),
                mode: AccessMode::ReadWrite,
            });
        }
        if granted.contains(Capability::ExternalStorage) {
            for path in ["/media", "/run/media"] {
                profile.rules.push(PathRule {
                    path: PathBuf::from(path),
                    mode: AccessMode::ReadWrite,
                });
            }
        }
        profile
    }

    /// Renders bubblewrap arguments (without the program to run).
    ///
    /// Missing host paths are tolerated through the `-try` bind variants.
    pub fn to_bubblewrap_args(&self) -> Result<Vec<String>, SecurityError> {
        let mut args: Vec<String> = vec!["--unshare-all".into()];
        if self.allow_network {
            args.push("--share-net".into());
        }
        args.extend(
            [
                "--die-with-parent",
                "--new-session",
                "--proc",
                "/proc",
                "--dev",
                "/dev",
            ]
            .map(String::from),
        );
        if self.private_tmp {
            args.extend(["--tmpfs", "/tmp"].map(String::from));
        }
        for rule in &self.rules {
            let path = validate_path(&rule.path)?;
            let flag = match rule.mode {
                AccessMode::ReadOnly => "--ro-bind-try",
                AccessMode::ReadWrite => "--bind-try",
            };
            args.extend([flag.to_string(), path.to_string(), path.to_string()]);
        }
        Ok(args)
    }
}

fn validate_path(path: &Path) -> Result<&str, SecurityError> {
    let invalid = || SecurityError::InvalidPath(path.display().to_string());
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        return Err(invalid());
    }
    path.to_str().ok_or_else(invalid)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contains_sequence(args: &[String], sequence: &[&str]) -> bool {
        args.windows(sequence.len()).any(|window| {
            window
                .iter()
                .map(String::as_str)
                .eq(sequence.iter().copied())
        })
    }

    #[test]
    fn minimal_profile_has_no_network_and_read_only_system() {
        let args = SandboxProfile::minimal()
            .to_bubblewrap_args()
            .expect("renders");
        assert_eq!(args[0], "--unshare-all");
        assert!(!args.iter().any(|arg| arg == "--share-net"));
        assert!(contains_sequence(&args, &["--ro-bind-try", "/usr", "/usr"]));
        assert!(contains_sequence(&args, &["--tmpfs", "/tmp"]));
        assert!(args.iter().any(|arg| arg == "--die-with-parent"));
        assert!(!args.iter().any(|arg| arg == "--bind-try"));
    }

    #[test]
    fn granted_capabilities_widen_the_profile() {
        let granted = PermissionSet::parse_list(["network", "home-files", "external-storage"])
            .expect("parses");
        let profile =
            SandboxProfile::for_app(&granted, Path::new("/var/lib/app"), Path::new("/home/user"));
        let args = profile.to_bubblewrap_args().expect("renders");
        assert!(args.iter().any(|arg| arg == "--share-net"));
        assert!(contains_sequence(
            &args,
            &["--bind-try", "/var/lib/app", "/var/lib/app"]
        ));
        assert!(contains_sequence(
            &args,
            &["--bind-try", "/home/user", "/home/user"]
        ));
        assert!(contains_sequence(
            &args,
            &["--bind-try", "/media", "/media"]
        ));
    }

    #[test]
    fn ungranted_profile_exposes_only_app_data() {
        let profile = SandboxProfile::for_app(
            &PermissionSet::new(),
            Path::new("/var/lib/app"),
            Path::new("/home/user"),
        );
        let args = profile.to_bubblewrap_args().expect("renders");
        assert!(!args.iter().any(|arg| arg == "--share-net"));
        assert!(!args.iter().any(|arg| arg == "/home/user"));
    }

    #[test]
    fn rejects_unsafe_paths() {
        for bad in ["relative/path", "/etc/../root", "../escape"] {
            let mut profile = SandboxProfile::minimal();
            profile.rules.push(PathRule {
                path: PathBuf::from(bad),
                mode: AccessMode::ReadOnly,
            });
            assert!(
                matches!(
                    profile.to_bubblewrap_args(),
                    Err(SecurityError::InvalidPath(_))
                ),
                "path '{bad}' should be rejected"
            );
        }
    }
}
