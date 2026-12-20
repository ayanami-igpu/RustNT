//! Hardware detection used to pre-select wizard defaults.
//!
//! The parsers are pure; the `detect_*` functions that read the system are thin
//! wrappers so the logic can be tested with sample data.

use std::fs;
use std::path::Path;

use crate::disk::{Firmware, MIN_DISK_BYTES};

/// GPU vendor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuVendor {
    /// NVIDIA (PCI vendor 10de).
    Nvidia,
    /// AMD (1002).
    Amd,
    /// Intel (8086).
    Intel,
    /// Anything else.
    Other,
}

/// Finds display controllers in `lspci -nn` output.
pub fn parse_gpus(lspci: &str) -> Vec<GpuVendor> {
    lspci
        .lines()
        .filter(|l| {
            l.contains("VGA compatible controller")
                || l.contains("3D controller")
                || l.contains("Display controller")
        })
        .map(|l| {
            let lower = l.to_ascii_lowercase();
            if lower.contains("[10de:") {
                GpuVendor::Nvidia
            } else if lower.contains("[1002:") {
                GpuVendor::Amd
            } else if lower.contains("[8086:") {
                GpuVendor::Intel
            } else {
                GpuVendor::Other
            }
        })
        .collect()
}

/// A disk the installer could use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskInfo {
    /// Device node, for example `/dev/sda`.
    pub device: String,
    /// Size in bytes.
    pub size_bytes: u64,
    /// Model string, if the kernel reports one.
    pub model: String,
    /// True for USB sticks and similar.
    pub removable: bool,
}

impl DiskInfo {
    /// True if the disk is large enough to install on.
    pub fn usable(&self) -> bool {
        self.size_bytes >= MIN_DISK_BYTES
    }

    /// One-line description.
    pub fn describe(&self) -> String {
        let gib = self.size_bytes / (1024 * 1024 * 1024);
        let model = if self.model.is_empty() {
            "unknown model"
        } else {
            &self.model
        };
        format!(
            "{} - {gib} GiB - {model}{}",
            self.device,
            if self.removable { " (removable)" } else { "" }
        )
    }
}

/// Lists block devices under a `/sys/block`-style directory, skipping loop,
/// RAM, device-mapper and optical devices. Internal disks come first, then
/// larger before smaller.
pub fn list_disks(sys_block: &Path) -> Vec<DiskInfo> {
    let Ok(entries) = fs::read_dir(sys_block) else {
        return Vec::new();
    };
    let mut disks = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if ["loop", "ram", "dm-", "sr", "zram", "md", "nbd", "fd"]
            .iter()
            .any(|p| name.starts_with(p))
        {
            continue;
        }
        let dir = entry.path();
        let read = |file: &str| fs::read_to_string(dir.join(file)).unwrap_or_default();
        let sectors: u64 = read("size").trim().parse().unwrap_or(0);
        if sectors == 0 {
            continue;
        }
        disks.push(DiskInfo {
            device: format!("/dev/{name}"),
            size_bytes: sectors * 512,
            model: read("device/model").trim().to_string(),
            removable: read("removable").trim() == "1",
        });
    }
    disks.sort_by(|a, b| {
        a.removable
            .cmp(&b.removable)
            .then(b.size_bytes.cmp(&a.size_bytes))
            .then(a.device.cmp(&b.device))
    });
    disks
}

/// Detects the firmware type of the running system.
pub fn detect_firmware() -> Firmware {
    if Path::new("/sys/firmware/efi").exists() {
        Firmware::Uefi
    } else {
        Firmware::Bios
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpus_are_found_by_vendor() {
        let out = "00:02.0 VGA compatible controller [0300]: Intel Corporation UHD [8086:9bc4]\n\
                   01:00.0 3D controller [0302]: NVIDIA Corporation GA107 [10DE:25a2]\n\
                   02:00.0 Ethernet controller [0200]: Realtek [10ec:8168]\n\
                   03:00.0 Display controller [0380]: AMD [1002:73bf]\n";
        assert_eq!(
            parse_gpus(out),
            vec![GpuVendor::Intel, GpuVendor::Nvidia, GpuVendor::Amd]
        );
        assert!(parse_gpus("").is_empty());
    }

    #[test]
    fn disks_are_filtered_and_ordered() {
        let root = std::env::temp_dir().join(format!("rustnt-sysblock-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let mk = |name: &str, sectors: u64, model: &str, removable: &str| {
            let d = root.join(name);
            fs::create_dir_all(d.join("device")).expect("mkdir");
            fs::write(d.join("size"), format!("{sectors}\n")).expect("size");
            fs::write(d.join("removable"), format!("{removable}\n")).expect("rem");
            fs::write(d.join("device/model"), format!("{model}  \n")).expect("model");
        };
        let gib = 2 * 1024 * 1024;
        mk("sda", 100 * gib, "Small SSD", "0");
        mk("nvme0n1", 500 * gib, "Big NVMe", "0");
        mk("sdb", 1000 * gib, "USB stick", "1");
        mk("loop0", 10 * gib, "", "0");
        mk("sr0", 1, "DVD", "1");
        mk("sdc", 0, "empty", "0");
        let disks = list_disks(&root);
        let names: Vec<&str> = disks.iter().map(|d| d.device.as_str()).collect();
        assert_eq!(names, vec!["/dev/nvme0n1", "/dev/sda", "/dev/sdb"]);
        assert_eq!(disks[0].model, "Big NVMe");
        assert!(disks[2].removable);
        assert!(disks[0].describe().contains("500 GiB"));
        assert!(disks[0].usable());
        let _ = fs::remove_dir_all(&root);
        assert!(list_disks(&root).is_empty());
    }
}
