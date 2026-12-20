//! The ordered commands of an installation.
//!
//! The plan is data. It never includes the user's password: setting it is a
//! separate step that must read the password from a secure prompt and pass it
//! on standard input, not on a command line.

use rustnt_compat::shellquote;

use crate::config::SystemConfig;
use crate::disk::{DiskPlan, Firmware, Role};
use crate::software::{self, SoftwareSelection};
use crate::InstallError;

/// Where the target system is mounted during installation.
pub const TARGET: &str = "/mnt/rustnt-target";

/// Debian suite installed as the base.
pub const DEBIAN_SUITE: &str = "stable";

/// One command of the plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// What the step does.
    pub description: String,
    /// Command and arguments (never run through a shell).
    pub command: Vec<String>,
    /// True if the step destroys data on the disk.
    pub destructive: bool,
}

pub(crate) fn step(description: &str, destructive: bool, words: &[&str]) -> Step {
    Step {
        description: description.to_string(),
        command: words.iter().map(|w| (*w).to_string()).collect(),
        destructive,
    }
}

pub(crate) fn in_target(description: &str, words: &[&str]) -> Step {
    let mut command = vec!["chroot".to_string(), TARGET.to_string()];
    command.extend(words.iter().map(|w| (*w).to_string()));
    Step {
        description: description.to_string(),
        command,
        destructive: false,
    }
}

/// Builds the installation steps for a disk plan and system settings.
///
/// The sfdisk script and `fstab` are written by the caller from
/// [`DiskPlan::render_sfdisk`] and [`DiskPlan::render_fstab`]; the steps refer
/// to them by the files `sfdisk.txt` (working directory) and `etc/fstab`
/// (inside the target).
pub fn build_steps(
    disk: &DiskPlan,
    config: &SystemConfig,
    software: &SoftwareSelection,
    mirror: &str,
) -> Result<Vec<Step>, InstallError> {
    config.validate()?;
    if !(mirror.starts_with("https://") || mirror.starts_with("http://"))
        || mirror
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
    {
        return Err(InstallError(format!(
            "'{mirror}' is not an http(s) mirror URL"
        )));
    }
    let root = disk
        .device_of(Role::Root)
        .ok_or_else(|| InstallError("the plan has no root partition".to_string()))?;
    let mut steps = vec![step(
        "Write the partition table (ERASES THE DISK)",
        true,
        &["sfdisk", "--no-reread", &disk.device, "--"],
    )];
    // sfdisk reads its script from standard input: the executor feeds sfdisk.txt.
    steps[0].command = vec!["sfdisk".into(), "--no-reread".into(), disk.device.clone()];

    if let Some(efi) = disk.device_of(Role::Efi) {
        steps.push(step(
            "Format the EFI system partition",
            true,
            &["mkfs.vfat", "-F", "32", &efi],
        ));
    }
    if let Some(swap) = disk.device_of(Role::Swap) {
        steps.push(step("Prepare swap", true, &["mkswap", &swap]));
    }
    steps.push(step(
        "Format the root partition",
        true,
        &[&format!("mkfs.{}", disk.root_fs.as_str()), "-f", &root],
    ));
    // mkfs.ext4 uses -F, not -f.
    if let Some(last) = steps.last_mut() {
        if disk.root_fs == crate::disk::RootFs::Ext4 {
            last.command[1] = "-F".into();
        }
    }
    steps.push(step(
        "Create the mount point",
        false,
        &["mkdir", "-p", TARGET],
    ));
    steps.push(step(
        "Mount the root partition",
        false,
        &["mount", &root, TARGET],
    ));
    if let Some(efi) = disk.device_of(Role::Efi) {
        let efi_dir = format!("{TARGET}/boot/efi");
        steps.push(step(
            "Create the EFI mount point",
            false,
            &["mkdir", "-p", &efi_dir],
        ));
        steps.push(step(
            "Mount the EFI system partition",
            false,
            &["mount", &efi, &efi_dir],
        ));
    }
    steps.push(step(
        "Install the Debian base system",
        false,
        &["debootstrap", "--arch=amd64", DEBIAN_SUITE, TARGET, mirror],
    ));
    for fs in ["dev", "proc", "sys"] {
        steps.push(step(
            &format!("Bind /{fs} into the target"),
            false,
            &[
                "mount",
                "--rbind",
                &format!("/{fs}"),
                &format!("{TARGET}/{fs}"),
            ],
        ));
    }
    steps.extend(software::apt_setup_steps(software, mirror));
    let bootloader: &[&str] = match disk.firmware {
        Firmware::Uefi => &["grub-efi-amd64", "efibootmgr"],
        Firmware::Bios => &["grub-pc"],
    };
    steps.extend(software::kernel_steps(software, bootloader));
    steps.push(software::apt_install(
        "Install base tools (sudo, locales, networking)",
        &["sudo", "locales", "network-manager"],
    ));
    steps.extend(software::software_steps(software));
    steps.push(step(
        "Set the host name",
        false,
        &[
            "sh",
            "-c",
            &format!(
                "printf '%s\\n' {} > {TARGET}/etc/hostname",
                shellquote::quote(&config.hostname)
            ),
        ],
    ));
    steps.push(in_target(
        "Set the time zone",
        &[
            "ln",
            "-sf",
            &format!("/usr/share/zoneinfo/{}", config.timezone),
            "/etc/localtime",
        ],
    ));
    steps.push(in_target(
        "Generate the locale",
        &[
            "sh",
            "-c",
            &format!(
                "echo '{} UTF-8' >> /etc/locale.gen && locale-gen",
                config.locale.trim_end_matches(".UTF-8").to_string() + ".UTF-8"
            ),
        ],
    ));
    steps.push(in_target(
        "Set the keyboard layout",
        &[
            "sh",
            "-c",
            &format!(
                "printf 'XKBLAYOUT=%s\\n' {} > /etc/default/keyboard",
                shellquote::quote(&format!("\"{}\"", config.keyboard))
            ),
        ],
    ));
    steps.push(in_target(
        "Create the first user (password is set separately)",
        &[
            "useradd",
            "--create-home",
            "--shell",
            "/bin/bash",
            "--groups",
            "sudo",
            &config.username,
        ],
    ));
    match disk.firmware {
        Firmware::Uefi => steps.push(in_target(
            "Install GRUB for UEFI",
            &[
                "grub-install",
                "--target=x86_64-efi",
                "--efi-directory=/boot/efi",
                "--bootloader-id=AyanamiOS",
            ],
        )),
        Firmware::Bios => steps.push(in_target(
            "Install GRUB for BIOS",
            &["grub-install", &disk.device],
        )),
    }
    steps.push(in_target("Write the GRUB configuration", &["update-grub"]));
    steps.push(step("Unmount the target", false, &["umount", "-R", TARGET]));
    Ok(steps)
}

/// Renders the steps as a reviewable shell script. Every word is quoted, and
/// destructive steps are preceded by a comment. The script is meant to be read
/// before it is run.
pub fn render_script(steps: &[Step]) -> String {
    let mut script = String::from("#!/bin/sh\n# AyanamiOS installation plan. Review before running; it erases the target disk.\nset -eu\n");
    for step in steps {
        script.push_str(&format!(
            "\n# {}{}\n",
            step.description,
            if step.destructive {
                " [DESTRUCTIVE]"
            } else {
                ""
            }
        ));
        script.push_str(&shellquote::join(&step.command));
        script.push('\n');
    }
    script
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::RootFs;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn config() -> SystemConfig {
        SystemConfig {
            hostname: "ayanami".into(),
            username: "rei".into(),
            locale: "en_US.UTF-8".into(),
            timezone: "Asia/Jakarta".into(),
            keyboard: "us".into(),
        }
    }

    fn lines(steps: &[Step]) -> Vec<String> {
        steps.iter().map(|s| s.command.join(" ")).collect()
    }

    #[test]
    fn uefi_plan_formats_mounts_and_installs() {
        let disk = DiskPlan::new(
            "/dev/nvme0n1",
            100 * GIB,
            Firmware::Uefi,
            Some(2048),
            RootFs::Ext4,
        )
        .expect("disk");
        let steps = build_steps(
            &disk,
            &config(),
            &SoftwareSelection::default(),
            "https://deb.debian.org/debian",
        )
        .expect("steps");
        let commands = lines(&steps);
        assert_eq!(commands[0], "sfdisk --no-reread /dev/nvme0n1");
        assert!(commands.contains(&"mkfs.vfat -F 32 /dev/nvme0n1p1".to_string()));
        assert!(commands.contains(&"mkswap /dev/nvme0n1p2".to_string()));
        assert!(commands.contains(&"mkfs.ext4 -F /dev/nvme0n1p3".to_string()));
        assert!(commands.contains(&"mount /dev/nvme0n1p3 /mnt/rustnt-target".to_string()));
        assert!(commands.contains(&"mount /dev/nvme0n1p1 /mnt/rustnt-target/boot/efi".to_string()));
        assert!(commands.contains(
            &"debootstrap --arch=amd64 stable /mnt/rustnt-target https://deb.debian.org/debian"
                .to_string()
        ));
        assert!(commands
            .iter()
            .any(|c| c.contains("grub-install --target=x86_64-efi")));
        assert_eq!(
            commands.last().map(String::as_str),
            Some("umount -R /mnt/rustnt-target")
        );
    }

    #[test]
    fn bios_btrfs_plan_differs() {
        let disk =
            DiskPlan::new("/dev/sda", 50 * GIB, Firmware::Bios, None, RootFs::Btrfs).expect("disk");
        let commands = lines(
            &build_steps(
                &disk,
                &config(),
                &SoftwareSelection::default(),
                "https://deb.debian.org/debian",
            )
            .expect("steps"),
        );
        assert!(commands.contains(&"mkfs.btrfs -f /dev/sda2".to_string()));
        assert!(commands
            .iter()
            .any(|c| c.ends_with("grub-install /dev/sda")));
        assert!(!commands
            .iter()
            .any(|c| c.contains("mkfs.vfat") || c.contains("efi")));
    }

    #[test]
    fn only_formatting_steps_are_destructive_and_order_is_safe() {
        let disk =
            DiskPlan::new("/dev/sda", 50 * GIB, Firmware::Uefi, None, RootFs::Ext4).expect("disk");
        let steps = build_steps(
            &disk,
            &config(),
            &SoftwareSelection::default(),
            "https://deb.debian.org/debian",
        )
        .expect("steps");
        let destructive: Vec<&str> = steps
            .iter()
            .filter(|s| s.destructive)
            .map(|s| s.command[0].as_str())
            .collect();
        assert_eq!(destructive, vec!["sfdisk", "mkfs.vfat", "mkfs.ext4"]);
        let first_mount = steps
            .iter()
            .position(|s| s.command[0] == "mount")
            .expect("mount");
        assert!(steps[..first_mount]
            .iter()
            .all(|s| s.command[0] != "debootstrap"));
        assert!(steps
            .iter()
            .all(|s| !s.command.join(" ").contains("password")));
    }

    #[test]
    fn invalid_input_is_rejected_before_any_step_is_built() {
        let disk =
            DiskPlan::new("/dev/sda", 50 * GIB, Firmware::Uefi, None, RootFs::Ext4).expect("disk");
        let mut bad = config();
        bad.username = "root".into();
        assert!(build_steps(
            &disk,
            &bad,
            &SoftwareSelection::default(),
            "https://deb.debian.org/debian"
        )
        .is_err());
        for mirror in ["ftp://x", "https://a b", "deb.debian.org", "https://x\n"] {
            assert!(
                build_steps(&disk, &config(), &SoftwareSelection::default(), mirror).is_err(),
                "{mirror:?}"
            );
        }
    }

    #[test]
    fn script_marks_destructive_steps_and_quotes_words() {
        let disk =
            DiskPlan::new("/dev/sda", 50 * GIB, Firmware::Uefi, None, RootFs::Ext4).expect("disk");
        let steps = build_steps(
            &disk,
            &config(),
            &SoftwareSelection::default(),
            "https://deb.debian.org/debian",
        )
        .expect("steps");
        let script = render_script(&steps);
        assert!(script.starts_with("#!/bin/sh\n"));
        assert!(script.contains("[DESTRUCTIVE]"));
        assert_eq!(script.matches("[DESTRUCTIVE]").count(), 3);
        assert!(script.contains("set -eu"));
        assert!(script.contains("/mnt/rustnt-target/etc/hostname"));
        assert!(script.contains("sh -c 'printf"));
    }
}
