//! Runs an installation plan.
//!
//! This is the only part of the installer that changes a machine, and it does
//! so through a [`Runner`], so the sequencing (partition table, UUIDs in
//! `fstab`, password on standard input) is tested without touching a disk.

use std::io::Write;
use std::process::{Command, Stdio};

use crate::disk::{DiskPlan, Role};
use crate::plan::{Step, TARGET};
use crate::{err, InstallError};

/// Performs the side effects of a plan.
pub trait Runner {
    /// Runs a command, optionally feeding `stdin`, and returns its standard
    /// output. A non-zero exit status is an error.
    fn run(&mut self, command: &[String], stdin: Option<&str>) -> Result<String, InstallError>;
    /// Writes a file (creating it) with the given contents.
    fn write_file(&mut self, path: &str, contents: &str) -> Result<(), InstallError>;
}

/// Runs commands on this machine.
pub struct SystemRunner;

impl Runner for SystemRunner {
    fn run(&mut self, command: &[String], stdin: Option<&str>) -> Result<String, InstallError> {
        let (program, args) = command
            .split_first()
            .ok_or_else(|| InstallError("empty command".into()))?;
        let mut child = Command::new(program)
            .args(args)
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| InstallError(format!("cannot start {program}: {e}")))?;
        if let (Some(text), Some(mut pipe)) = (stdin, child.stdin.take()) {
            pipe.write_all(text.as_bytes())
                .map_err(|e| InstallError(format!("cannot write to {program}: {e}")))?;
        }
        let out = child
            .wait_with_output()
            .map_err(|e| InstallError(format!("{program} failed: {e}")))?;
        if !out.status.success() {
            return err(format!(
                "{program} exited with {}: {}",
                out.status,
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    }

    fn write_file(&mut self, path: &str, contents: &str) -> Result<(), InstallError> {
        std::fs::write(path, contents)
            .map_err(|e| InstallError(format!("cannot write {path}: {e}")))
    }
}

/// Executes `steps`. `on_step(index, total, step)` is called before each one.
///
/// - the first `sfdisk` step receives the partition script on standard input;
/// - after `debootstrap`, `fstab` is written using UUIDs read with `blkid`;
/// - after `useradd`, the password is set through `chpasswd` on standard
///   input, never on a command line.
///
/// Stops at the first failure and reports which step failed.
pub fn execute(
    disk: &DiskPlan,
    steps: &[Step],
    username: &str,
    password: &str,
    runner: &mut dyn Runner,
    on_step: &mut dyn FnMut(usize, usize, &Step),
) -> Result<(), InstallError> {
    if password.contains('\n') {
        return err("the password must not contain a line break");
    }
    for (i, step) in steps.iter().enumerate() {
        on_step(i + 1, steps.len(), step);
        let fail =
            |e: InstallError| InstallError(format!("step {} ({}): {e}", i + 1, step.description));
        let program = step.command.first().map(String::as_str).unwrap_or("");
        let stdin = (program == "sfdisk").then(|| disk.render_sfdisk());
        runner.run(&step.command, stdin.as_deref()).map_err(fail)?;
        match program {
            "debootstrap" => {
                let mut uuids = Vec::new();
                for role in [Role::Efi, Role::Swap, Role::Root] {
                    if let Some(dev) = disk.device_of(role) {
                        let out = runner
                            .run(
                                &[
                                    "blkid".into(),
                                    "-s".into(),
                                    "UUID".into(),
                                    "-o".into(),
                                    "value".into(),
                                    dev,
                                ],
                                None,
                            )
                            .map_err(fail)?;
                        uuids.push((role, out.trim().to_string()));
                    }
                }
                let fstab = disk
                    .render_fstab(&|role| {
                        uuids
                            .iter()
                            .find(|(r, _)| *r == role)
                            .map(|(_, u)| u.clone())
                    })
                    .map_err(fail)?;
                runner
                    .write_file(&format!("{TARGET}/etc/fstab"), &fstab)
                    .map_err(fail)?;
            }
            _ if step.command.iter().any(|w| w == "useradd") => {
                runner
                    .run(
                        &["chroot".into(), TARGET.into(), "chpasswd".into()],
                        Some(&format!("{username}:{password}\n")),
                    )
                    .map_err(fail)?;
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SystemConfig;
    use crate::disk::{Firmware, RootFs};
    use crate::plan::build_steps;
    use crate::software::SoftwareSelection;

    #[derive(Default)]
    struct Fake {
        calls: Vec<(String, Option<String>)>,
        files: Vec<(String, String)>,
        fail_on: Option<&'static str>,
    }

    impl Runner for Fake {
        fn run(&mut self, command: &[String], stdin: Option<&str>) -> Result<String, InstallError> {
            let line = command.join(" ");
            if self.fail_on.is_some_and(|f| line.contains(f)) {
                return err("boom");
            }
            self.calls.push((line.clone(), stdin.map(str::to_string)));
            Ok(if command[0] == "blkid" {
                format!("uuid-{}\n", command[5].rsplit('/').next().unwrap_or("x"))
            } else {
                String::new()
            })
        }
        fn write_file(&mut self, path: &str, contents: &str) -> Result<(), InstallError> {
            self.files.push((path.into(), contents.into()));
            Ok(())
        }
    }

    fn setup() -> (DiskPlan, Vec<Step>) {
        let disk = DiskPlan::new(
            "/dev/sda",
            50 * 1024 * 1024 * 1024,
            Firmware::Uefi,
            Some(1024),
            RootFs::Ext4,
        )
        .expect("disk");
        let config = SystemConfig {
            hostname: "ayanami".into(),
            username: "rei".into(),
            locale: "en_US.UTF-8".into(),
            timezone: "UTC".into(),
            keyboard: "us".into(),
        };
        let steps = build_steps(
            &disk,
            &config,
            &SoftwareSelection::default(),
            "https://deb.debian.org/debian",
        )
        .expect("steps");
        (disk, steps)
    }

    #[test]
    fn runs_in_order_with_partition_script_fstab_and_password() {
        let (disk, steps) = setup();
        let mut fake = Fake::default();
        let mut seen = 0;
        execute(
            &disk,
            &steps,
            "rei",
            "s3cret-pass",
            &mut fake,
            &mut |_, _, _| seen += 1,
        )
        .expect("run");
        assert_eq!(seen, steps.len());
        let (first, stdin) = &fake.calls[0];
        assert!(first.starts_with("sfdisk"));
        assert_eq!(stdin.as_deref(), Some(disk.render_sfdisk().as_str()));
        let (path, fstab) = &fake.files[0];
        assert_eq!(path, "/mnt/rustnt-target/etc/fstab");
        assert!(fstab.contains("UUID=uuid-sda3 / ext4"));
        let deb = fake
            .calls
            .iter()
            .position(|(c, _)| c.starts_with("debootstrap"))
            .expect("deb");
        let blk = fake
            .calls
            .iter()
            .position(|(c, _)| c.starts_with("blkid"))
            .expect("blkid");
        assert!(deb < blk);
        let (pw, input) = fake
            .calls
            .iter()
            .find(|(c, _)| c.ends_with("chpasswd"))
            .expect("chpasswd");
        assert_eq!(input.as_deref(), Some("rei:s3cret-pass\n"));
        assert!(!pw.contains("s3cret-pass"));
        assert!(fake.calls.iter().all(|(c, _)| !c.contains("s3cret-pass")));
    }

    #[test]
    fn stops_at_the_first_failure_and_names_the_step() {
        let (disk, steps) = setup();
        let mut fake = Fake {
            fail_on: Some("debootstrap"),
            ..Fake::default()
        };
        let e = execute(
            &disk,
            &steps,
            "rei",
            "longpassword",
            &mut fake,
            &mut |_, _, _| {},
        )
        .expect_err("fails");
        assert!(e.0.contains("Install the Debian base system"), "{e}");
        assert!(fake.calls.iter().all(|(c, _)| !c.contains("grub-install")));
        assert!(fake.files.is_empty());
    }

    #[test]
    fn plan_installs_sudo_before_creating_the_user_and_sets_the_keyboard() {
        let (_, steps) = setup();
        let lines: Vec<String> = steps.iter().map(|s| s.command.join(" ")).collect();
        let sudo = lines
            .iter()
            .position(|l| l.contains("sudo locales"))
            .expect("sudo");
        let user = lines
            .iter()
            .position(|l| l.contains("useradd"))
            .expect("useradd");
        assert!(sudo < user);
        assert!(lines
            .iter()
            .any(|l| l.contains("/etc/default/keyboard") && l.contains("XKBLAYOUT")));
    }

    #[test]
    fn system_runner_feeds_stdin_and_reports_failures() {
        let mut r = SystemRunner;
        let out = r.run(&["cat".into()], Some("hello")).expect("cat");
        assert_eq!(out, "hello");
        let e = r.run(&["false".into()], None).expect_err("false");
        assert!(e.0.contains("exited"));
        assert!(r.run(&["/nonexistent-program".into()], None).is_err());
    }
}
