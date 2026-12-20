//! The setup wizard as a state machine.
//!
//! Every page starts with a working default, so a user can click Next through
//! the whole wizard. Only two things cannot be defaulted on purpose: a
//! password for the new account, and an explicit confirmation that the disk
//! will be erased.

use crate::config::SystemConfig;
use crate::disk::{DiskPlan, Firmware, RootFs};
use crate::hardware::{DiskInfo, GpuVendor};
use crate::plan::{build_steps, Step};
use crate::software::SoftwareSelection;
use crate::{err, InstallError};

/// Minimum password length.
pub const MIN_PASSWORD_LEN: usize = 8;

/// Default Debian mirror.
pub const DEFAULT_MIRROR: &str = "https://deb.debian.org/debian";

/// Wizard pages, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Page {
    /// Welcome.
    Welcome,
    /// Language, time zone and keyboard.
    Region,
    /// Target disk.
    Disk,
    /// Kernel, browsers, Wine and drivers.
    Software,
    /// Host name, user name and password.
    Account,
    /// Summary and erase confirmation.
    Review,
    /// Running the installation.
    Installing,
    /// Finished.
    Done,
}

impl Page {
    const ORDER: [Page; 8] = [
        Page::Welcome,
        Page::Region,
        Page::Disk,
        Page::Software,
        Page::Account,
        Page::Review,
        Page::Installing,
        Page::Done,
    ];

    fn index(self) -> usize {
        Page::ORDER.iter().position(|p| *p == self).unwrap_or(0)
    }

    /// Page title.
    pub fn title(self) -> &'static str {
        match self {
            Page::Welcome => "Welcome to AyanamiOS",
            Page::Region => "Language, time zone and keyboard",
            Page::Disk => "Choose the disk",
            Page::Software => "Choose software",
            Page::Account => "Create your account",
            Page::Review => "Review and install",
            Page::Installing => "Installing",
            Page::Done => "All done",
        }
    }
}

/// Wizard state.
#[derive(Debug, Clone)]
pub struct Wizard {
    page: Page,
    /// System settings.
    pub config: SystemConfig,
    /// Chosen software.
    pub software: SoftwareSelection,
    /// Disks found on this machine.
    pub disks: Vec<DiskInfo>,
    /// Index into `disks`.
    pub disk_index: usize,
    /// Firmware of this machine.
    pub firmware: Firmware,
    /// Root file system.
    pub root_fs: RootFs,
    /// Swap size in MiB, `None` for no swap.
    pub swap_mib: Option<u64>,
    password: String,
    password_confirm: String,
    erase_confirmed: bool,
}

impl Wizard {
    /// Starts a wizard with defaults. The largest internal usable disk is
    /// preselected, and NVIDIA's driver is preselected only if an NVIDIA GPU
    /// was detected.
    pub fn new(disks: Vec<DiskInfo>, gpus: &[GpuVendor], firmware: Firmware) -> Self {
        let disk_index = disks.iter().position(DiskInfo::usable).unwrap_or(0);
        let software = SoftwareSelection {
            nvidia: gpus.contains(&GpuVendor::Nvidia),
            ..SoftwareSelection::default()
        };
        Wizard {
            page: Page::Welcome,
            config: SystemConfig {
                hostname: "ayanami".into(),
                username: "user".into(),
                locale: "en_US.UTF-8".into(),
                timezone: "UTC".into(),
                keyboard: "us".into(),
            },
            software,
            disks,
            disk_index,
            firmware,
            root_fs: RootFs::Ext4,
            swap_mib: Some(2048),
            password: String::new(),
            password_confirm: String::new(),
            erase_confirmed: false,
        }
    }

    /// Current page.
    pub fn page(&self) -> Page {
        self.page
    }

    /// Progress as (current step, total steps) over the user-facing pages.
    pub fn progress(&self) -> (usize, usize) {
        (self.page.index() + 1, Page::ORDER.len())
    }

    /// Sets the account password and its confirmation.
    pub fn set_password(&mut self, password: &str, confirm: &str) {
        self.password = password.to_string();
        self.password_confirm = confirm.to_string();
    }

    /// Records whether the user confirmed that the disk will be erased.
    pub fn confirm_erase(&mut self, yes: bool) {
        self.erase_confirmed = yes;
    }

    /// The disk currently selected.
    pub fn selected_disk(&self) -> Option<&DiskInfo> {
        self.disks.get(self.disk_index)
    }

    /// The password, for the executor to pass on standard input. It is never
    /// part of the plan.
    pub fn password(&self) -> &str {
        &self.password
    }

    fn check(&self) -> Result<(), InstallError> {
        match self.page {
            Page::Region => {
                crate::config::validate_locale(&self.config.locale)?;
                crate::config::validate_timezone(&self.config.timezone)?;
                crate::config::validate_keyboard(&self.config.keyboard)
            }
            Page::Disk => match self.selected_disk() {
                None => err("no disk was found; connect a disk of at least 8 GiB"),
                Some(d) if !d.usable() => err(format!("{} is too small (8 GiB minimum)", d.device)),
                Some(_) => Ok(()),
            },
            Page::Account => {
                crate::config::validate_hostname(&self.config.hostname)?;
                crate::config::validate_username(&self.config.username)?;
                if self.password.chars().count() < MIN_PASSWORD_LEN {
                    return err(format!(
                        "the password needs at least {MIN_PASSWORD_LEN} characters"
                    ));
                }
                if self.password != self.password_confirm {
                    return err("the two passwords do not match");
                }
                Ok(())
            }
            Page::Review => {
                if !self.erase_confirmed {
                    return err("confirm that the selected disk will be erased to continue");
                }
                self.build_plan(DEFAULT_MIRROR).map(|_| ())
            }
            _ => Ok(()),
        }
    }

    /// Goes to the next page if the current one is valid.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Page, InstallError> {
        self.check()?;
        if self.page != Page::Done {
            self.page = Page::ORDER[self.page.index() + 1];
        }
        Ok(self.page)
    }

    /// Goes back one page. Not possible once installing has started.
    pub fn back(&mut self) -> Page {
        if self.page > Page::Welcome && self.page <= Page::Review {
            self.page = Page::ORDER[self.page.index() - 1];
        }
        self.page
    }

    /// The disk layout for the selected disk.
    pub fn disk_plan(&self) -> Result<DiskPlan, InstallError> {
        let disk = self
            .selected_disk()
            .ok_or_else(|| InstallError("no disk selected".into()))?;
        DiskPlan::new(
            &disk.device,
            disk.size_bytes,
            self.firmware,
            self.swap_mib,
            self.root_fs,
        )
    }

    /// The installation steps for the current choices. Never contains the
    /// password.
    pub fn build_plan(&self, mirror: &str) -> Result<Vec<Step>, InstallError> {
        build_steps(&self.disk_plan()?, &self.config, &self.software, mirror)
    }

    /// Lines for the review page. Never contains the password.
    pub fn summary(&self) -> Vec<String> {
        let mut lines = vec![
            match self.selected_disk() {
                Some(d) => format!("Disk (ERASED): {}", d.describe()),
                None => "Disk: none".to_string(),
            },
            format!(
                "Boot mode: {}",
                if self.firmware == Firmware::Uefi {
                    "UEFI"
                } else {
                    "BIOS"
                }
            ),
            format!("Language: {}", self.config.locale),
            format!("Time zone: {}", self.config.timezone),
            format!("Keyboard: {}", self.config.keyboard),
            format!("Computer name: {}", self.config.hostname),
            format!("User: {}", self.config.username),
        ];
        lines.extend(self.software.summary());
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk(name: &str, gib: u64, removable: bool) -> DiskInfo {
        DiskInfo {
            device: format!("/dev/{name}"),
            size_bytes: gib * 1024 * 1024 * 1024,
            model: "Test".into(),
            removable,
        }
    }

    fn wizard() -> Wizard {
        Wizard::new(
            vec![disk("sda", 100, false)],
            &[GpuVendor::Intel],
            Firmware::Uefi,
        )
    }

    #[test]
    fn next_next_works_with_only_a_password_and_the_erase_tick() {
        let mut w = wizard();
        assert_eq!(w.next(), Ok(Page::Region));
        assert_eq!(w.next(), Ok(Page::Disk));
        assert_eq!(w.next(), Ok(Page::Software));
        assert_eq!(w.next(), Ok(Page::Account));
        // The only two deliberate stops.
        assert!(w.next().is_err());
        w.set_password("correct horse", "correct horse");
        assert_eq!(w.next(), Ok(Page::Review));
        assert!(w.next().is_err());
        w.confirm_erase(true);
        assert_eq!(w.next(), Ok(Page::Installing));
        assert_eq!(w.next(), Ok(Page::Done));
        assert_eq!(w.next(), Ok(Page::Done));
    }

    #[test]
    fn defaults_are_wine_ready() {
        let w = wizard();
        assert!(w.software.wine && w.software.firefox);
        assert!(!w.software.chrome && !w.software.nvidia);
        let plan = w.build_plan(DEFAULT_MIRROR).expect("plan");
        let all: String = plan
            .iter()
            .map(|s| s.command.join(" "))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(all.contains("linux-image-amd64"));
        assert!(all.contains("wine32:i386"));
    }

    #[test]
    fn nvidia_is_preselected_only_when_detected() {
        let w = Wizard::new(
            vec![disk("sda", 100, false)],
            &[GpuVendor::Nvidia],
            Firmware::Uefi,
        );
        assert!(w.software.nvidia);
        assert!(!wizard().software.nvidia);
    }

    #[test]
    fn internal_disk_is_preferred_and_small_disks_block() {
        let w = Wizard::new(
            vec![disk("sda", 100, false), disk("sdb", 500, true)],
            &[],
            Firmware::Bios,
        );
        assert_eq!(
            w.selected_disk().map(|d| d.device.as_str()),
            Some("/dev/sda")
        );
        let mut small = Wizard::new(vec![disk("sda", 4, false)], &[], Firmware::Bios);
        small.next().expect("region");
        small.next().expect("disk page");
        assert!(small.next().is_err());
        let mut none = Wizard::new(vec![], &[], Firmware::Bios);
        none.next().expect("region");
        none.next().expect("disk page");
        assert!(none.next().is_err());
    }

    #[test]
    fn password_rules() {
        let mut w = wizard();
        for _ in 0..4 {
            w.next().expect("page");
        }
        w.set_password("short", "short");
        assert!(w.next().is_err());
        w.set_password("longenough", "different1");
        assert!(w.next().is_err());
        w.config.username = "root".into();
        w.set_password("longenough", "longenough");
        assert!(w.next().is_err());
    }

    #[test]
    fn back_is_blocked_after_install_starts_and_password_never_leaks() {
        let mut w = wizard();
        for _ in 0..4 {
            w.next().expect("page");
        }
        w.set_password("s3cret-pass", "s3cret-pass");
        w.confirm_erase(true);
        assert_eq!(w.back(), Page::Software);
        w.next().expect("account");
        w.next().expect("review");
        w.next().expect("installing");
        assert_eq!(w.back(), Page::Installing);
        let plan = w.build_plan(DEFAULT_MIRROR).expect("plan");
        assert!(plan
            .iter()
            .all(|s| !s.command.join(" ").contains("s3cret-pass")));
        assert!(w.summary().iter().all(|l| !l.contains("s3cret-pass")));
        assert_eq!(w.password(), "s3cret-pass");
        assert_eq!(w.progress(), (7, 8));
    }
}
