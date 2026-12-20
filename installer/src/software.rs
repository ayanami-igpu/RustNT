//! Optional software chosen in the installer: kernel, browsers, Wine and
//! drivers.
//!
//! Everything is a plan step run inside the target chroot. Nothing here
//! installs anything by itself.
//!
//! Notes that matter:
//! - "Firefox" is Debian's `firefox-esr`.
//! - Chrome is proprietary and comes from Google's apt repository. The signing
//!   key is downloaded at install time; this crate cannot verify its
//!   fingerprint offline.
//! - NVIDIA's driver and most firmware live in Debian's `contrib`, `non-free`
//!   and `non-free-firmware` components, which are enabled only when needed.
//! - The kernel is always Debian's. AyanamiOS does not ship its own kernel.

use rustnt_compat::shellquote;

use crate::plan::{in_target, Step};

/// Which Debian kernel to install.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kernel {
    /// Debian stable's kernel. New enough for Wine's esync and fsync
    /// (Linux 5.16+). This is the default.
    Default,
    /// The newest kernel from `stable-backports`: better support for very new
    /// hardware, at the cost of less testing.
    Latest,
    /// The real-time kernel (`linux-image-rt-amd64`), for audio work.
    Realtime,
}

impl Kernel {
    /// All kernels, default first.
    pub const ALL: [Kernel; 3] = [Kernel::Default, Kernel::Latest, Kernel::Realtime];

    /// Short label for menus.
    pub fn label(self) -> &'static str {
        match self {
            Kernel::Default => "Default (Debian stable, ready for Wine)",
            Kernel::Latest => "Latest (stable-backports, newest hardware)",
            Kernel::Realtime => "Real-time (low-latency audio)",
        }
    }

    fn packages(self) -> &'static [&'static str] {
        match self {
            Kernel::Default | Kernel::Latest => &["linux-image-amd64", "linux-headers-amd64"],
            Kernel::Realtime => &["linux-image-rt-amd64", "linux-headers-rt-amd64"],
        }
    }
}

/// What the user wants installed besides the base system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoftwareSelection {
    /// Kernel flavour.
    pub kernel: Kernel,
    /// Firefox ESR from Debian.
    pub firefox: bool,
    /// Google Chrome from Google's repository (proprietary).
    pub chrome: bool,
    /// Wine with 32-bit support, winetricks and Vulkan translation layers.
    pub wine: bool,
    /// NVIDIA proprietary driver (non-free).
    pub nvidia: bool,
    /// Wi-Fi and common hardware firmware (non-free-firmware).
    pub firmware: bool,
    /// Bluetooth stack.
    pub bluetooth: bool,
    /// Printing (CUPS).
    pub printing: bool,
}

impl Default for SoftwareSelection {
    /// The "just next" choice: stock kernel, Firefox, Wine and firmware.
    fn default() -> Self {
        SoftwareSelection {
            kernel: Kernel::Default,
            firefox: true,
            chrome: false,
            wine: true,
            nvidia: false,
            firmware: true,
            bluetooth: false,
            printing: false,
        }
    }
}

impl SoftwareSelection {
    /// True if Debian's `contrib`, `non-free` and `non-free-firmware`
    /// components are needed.
    pub fn needs_nonfree(&self) -> bool {
        self.nvidia || self.firmware
    }

    /// Human-readable lines for the review page.
    pub fn summary(&self) -> Vec<String> {
        let mut lines = vec![format!("Kernel: {}", self.kernel.label())];
        let flags = [
            (self.firefox, "Firefox"),
            (self.chrome, "Google Chrome (proprietary)"),
            (self.wine, "Wine (with 32-bit support, winetricks, DXVK)"),
            (self.nvidia, "NVIDIA proprietary driver"),
            (self.firmware, "Wi-Fi and hardware firmware"),
            (self.bluetooth, "Bluetooth"),
            (self.printing, "Printing"),
        ];
        for (on, name) in flags {
            if on {
                lines.push(format!("Install: {name}"));
            }
        }
        lines
    }
}

pub(crate) fn apt_install(description: &str, packages: &[&str]) -> Step {
    let mut words = vec![
        "env",
        "DEBIAN_FRONTEND=noninteractive",
        "apt-get",
        "install",
        "-y",
    ];
    words.extend_from_slice(packages);
    in_target(description, &words)
}

/// Steps that configure apt in the target. Run after debootstrap and before
/// any package is installed.
pub fn apt_setup_steps(sel: &SoftwareSelection, mirror: &str) -> Vec<Step> {
    let components = if sel.needs_nonfree() {
        "main contrib non-free non-free-firmware"
    } else {
        "main"
    };
    let m = mirror.trim_end_matches('/');
    let mut list = format!(
        "deb {m} stable {components}\ndeb {m} stable-updates {components}\ndeb https://security.debian.org/debian-security stable-security {components}\n"
    );
    if sel.kernel == Kernel::Latest {
        list.push_str(&format!("deb {m} stable-backports {components}\n"));
    }
    let mut steps = vec![in_target(
        "Write the apt sources",
        &[
            "sh",
            "-c",
            &format!(
                "printf %s {} > /etc/apt/sources.list",
                shellquote::quote(&list)
            ),
        ],
    )];
    if sel.wine {
        steps.push(in_target(
            "Enable 32-bit packages (needed by Wine)",
            &["dpkg", "--add-architecture", "i386"],
        ));
    }
    steps.push(in_target("Refresh package lists", &["apt-get", "update"]));
    steps
}

/// Steps that install the kernel (before the boot loader is configured).
pub fn kernel_steps(sel: &SoftwareSelection, bootloader: &[&str]) -> Vec<Step> {
    let mut words = vec![
        "env",
        "DEBIAN_FRONTEND=noninteractive",
        "apt-get",
        "install",
        "-y",
    ];
    if sel.kernel == Kernel::Latest {
        words.extend_from_slice(&["-t", "stable-backports"]);
    }
    words.extend_from_slice(sel.kernel.packages());
    words.extend_from_slice(bootloader);
    vec![in_target("Install the kernel and boot loader", &words)]
}

/// Steps that install the chosen applications and drivers.
pub fn software_steps(sel: &SoftwareSelection) -> Vec<Step> {
    let mut steps = Vec::new();
    if sel.firefox {
        steps.push(apt_install("Install Firefox ESR", &["firefox-esr"]));
    }
    if sel.chrome {
        steps.push(apt_install(
            "Install tools to fetch Google's repository key",
            &["ca-certificates", "curl", "gnupg"],
        ));
        steps.push(in_target(
            "Add Google's signing key (fingerprint is not verified by the installer)",
            &[
                "sh",
                "-c",
                "mkdir -p /etc/apt/keyrings && curl -fsSL https://dl.google.com/linux/linux_signing_key.pub | gpg --dearmor --yes -o /etc/apt/keyrings/google-chrome.gpg",
            ],
        ));
        steps.push(in_target(
            "Add Google's Chrome repository",
            &[
                "sh",
                "-c",
                "echo 'deb [arch=amd64 signed-by=/etc/apt/keyrings/google-chrome.gpg] https://dl.google.com/linux/chrome/deb/ stable main' > /etc/apt/sources.list.d/google-chrome.list",
            ],
        ));
        steps.push(in_target("Refresh package lists", &["apt-get", "update"]));
        steps.push(apt_install(
            "Install Google Chrome",
            &["google-chrome-stable"],
        ));
    }
    if sel.wine {
        steps.push(apt_install(
            "Install Wine, winetricks and Vulkan layers",
            &[
                "wine",
                "wine64",
                "libwine",
                "wine32:i386",
                "winetricks",
                "dxvk",
                "libvulkan1",
                "mesa-vulkan-drivers",
            ],
        ));
    }
    if sel.nvidia {
        steps.push(apt_install(
            "Install the NVIDIA proprietary driver",
            &["nvidia-driver", "firmware-misc-nonfree"],
        ));
    }
    if sel.firmware {
        steps.push(apt_install(
            "Install Wi-Fi and hardware firmware",
            &[
                "firmware-linux",
                "firmware-iwlwifi",
                "firmware-realtek",
                "firmware-atheros",
            ],
        ));
    }
    if sel.bluetooth {
        steps.push(apt_install("Install Bluetooth", &["bluez"]));
    }
    if sel.printing {
        steps.push(apt_install("Install printing support", &["cups"]));
    }
    steps
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;

    fn cmds(steps: &[Step]) -> Vec<String> {
        steps.iter().map(|s| s.command.join(" ")).collect()
    }

    #[test]
    fn default_is_wine_ready_and_free_of_proprietary_browsers() {
        let sel = SoftwareSelection::default();
        assert_eq!(sel.kernel, Kernel::Default);
        assert!(sel.wine && sel.firefox && sel.firmware);
        assert!(!sel.chrome && !sel.nvidia);
        let all = cmds(&software_steps(&sel)).join("\n");
        assert!(all.contains("wine32:i386"));
        assert!(all.contains("firefox-esr"));
        assert!(!all.contains("google-chrome"));
    }

    #[test]
    fn wine_enables_i386_before_update() {
        let steps = cmds(&apt_setup_steps(
            &SoftwareSelection::default(),
            "https://deb.debian.org/debian",
        ));
        let arch = steps
            .iter()
            .position(|c| c.contains("--add-architecture i386"))
            .expect("arch");
        let update = steps
            .iter()
            .position(|c| c.ends_with("apt-get update"))
            .expect("update");
        assert!(arch < update);
        let mut sel = SoftwareSelection::default();
        sel.wine = false;
        assert!(!cmds(&apt_setup_steps(&sel, "https://m.example/debian"))
            .iter()
            .any(|c| c.contains("i386")));
    }

    #[test]
    fn nonfree_components_only_when_needed() {
        let mut sel = SoftwareSelection::default();
        sel.firmware = false;
        let list = &apt_setup_steps(&sel, "https://deb.debian.org/debian")[0].command[4];
        assert!(!list.contains("non-free"));
        sel.nvidia = true;
        let list = &apt_setup_steps(&sel, "https://deb.debian.org/debian")[0].command[4];
        assert!(list.contains("contrib non-free non-free-firmware"));
        assert!(list.contains("stable-security"));
    }

    #[test]
    fn kernel_flavours() {
        let mut sel = SoftwareSelection::default();
        let k = cmds(&kernel_steps(&sel, &["grub-pc"]));
        assert!(k[0].ends_with("linux-image-amd64 linux-headers-amd64 grub-pc"));
        sel.kernel = Kernel::Latest;
        assert!(cmds(&kernel_steps(&sel, &[]))[0].contains("-t stable-backports linux-image-amd64"));
        assert!(
            apt_setup_steps(&sel, "https://deb.debian.org/debian")[0].command[4]
                .contains("stable-backports")
        );
        sel.kernel = Kernel::Realtime;
        assert!(cmds(&kernel_steps(&sel, &[]))[0].contains("linux-image-rt-amd64"));
    }

    #[test]
    fn chrome_uses_googles_repo_with_a_keyring() {
        let mut sel = SoftwareSelection::default();
        sel.chrome = true;
        let all = cmds(&software_steps(&sel)).join("\n");
        assert!(all.contains("signed-by=/etc/apt/keyrings/google-chrome.gpg"));
        assert!(all.contains("google-chrome-stable"));
        let key = all.find("linux_signing_key.pub").expect("key");
        let pkg = all.find("google-chrome-stable").expect("pkg");
        assert!(key < pkg);
    }

    #[test]
    fn optional_drivers_follow_the_selection() {
        let mut sel = SoftwareSelection::default();
        sel.nvidia = true;
        sel.bluetooth = true;
        sel.printing = true;
        let all = cmds(&software_steps(&sel)).join("\n");
        for p in ["nvidia-driver", "bluez", "cups", "firmware-iwlwifi"] {
            assert!(all.contains(p), "{p}");
        }
        assert!(sel.summary().iter().any(|l| l.contains("NVIDIA")));
    }

    #[test]
    fn mirror_with_quotes_cannot_break_out_of_the_shell() {
        let steps = apt_setup_steps(&SoftwareSelection::default(), "https://x.example/it's");
        let script = crate::plan::render_script(&steps);
        assert!(script.contains("'\\''"));
    }
}
