//! Disk layout planning.

use crate::{err, InstallError};

const MIB: u64 = 1024 * 1024;
const GPT_EFI: &str = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B";
const GPT_BIOS_BOOT: &str = "21686148-6449-6E6F-744E-656564454649";
const GPT_SWAP: &str = "0657FD6D-A4AB-43C4-84E5-0933C84B4F4F";
const GPT_LINUX: &str = "0FC63DAF-8483-4772-8E79-3D69D8477DE4";

/// Smallest disk that can hold a system.
pub const MIN_DISK_BYTES: u64 = 8 * 1024 * MIB;

/// How the machine boots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Firmware {
    /// UEFI: an EFI system partition is needed.
    Uefi,
    /// Legacy BIOS: GRUB needs a BIOS boot partition on GPT.
    Bios,
}

/// File system of the root partition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootFs {
    /// ext4.
    Ext4,
    /// Btrfs.
    Btrfs,
}

impl RootFs {
    /// Name as used by `mkfs.<name>` and `fstab`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ext4 => "ext4",
            Self::Btrfs => "btrfs",
        }
    }
}

/// Purpose of a partition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// EFI system partition, mounted at `/boot/efi`.
    Efi,
    /// BIOS boot partition for GRUB.
    BiosBoot,
    /// Swap space.
    Swap,
    /// The root file system.
    Root,
}

/// One planned partition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Partition {
    /// Partition number, starting at 1.
    pub number: u32,
    /// Purpose.
    pub role: Role,
    /// Size in MiB; `None` means the rest of the disk.
    pub size_mib: Option<u64>,
}

/// A complete plan for one disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskPlan {
    /// Device path, for example `/dev/sda`.
    pub device: String,
    /// Firmware type.
    pub firmware: Firmware,
    /// Root file system.
    pub root_fs: RootFs,
    /// Partitions in disk order.
    pub partitions: Vec<Partition>,
}

/// Checks a whole-disk device path: `/dev/sdX`, `/dev/vdX`, `/dev/hdX`,
/// `/dev/nvmeXnY` or `/dev/mmcblkX`. Partition paths are rejected.
pub fn validate_device(path: &str) -> Result<(), InstallError> {
    let name = path
        .strip_prefix("/dev/")
        .ok_or_else(|| InstallError(format!("'{path}' is not a device path under /dev")))?;
    let letters_only = |rest: &str| {
        !rest.is_empty() && rest.len() <= 3 && rest.bytes().all(|b| b.is_ascii_lowercase())
    };
    let digits_only = |rest: &str| {
        !rest.is_empty() && rest.len() <= 3 && rest.bytes().all(|b| b.is_ascii_digit())
    };
    let valid = if let Some(rest) = name.strip_prefix("nvme") {
        rest.split_once('n').is_some_and(|(controller, namespace)| {
            digits_only(controller) && digits_only(namespace)
        })
    } else if let Some(rest) = name.strip_prefix("mmcblk") {
        digits_only(rest)
    } else {
        ["sd", "vd", "hd"]
            .iter()
            .any(|prefix| name.strip_prefix(prefix).is_some_and(letters_only))
    };
    if valid {
        Ok(())
    } else {
        err(format!(
            "'{path}' is not a whole-disk device (partitions are not accepted)"
        ))
    }
}

/// Device path of partition `number` on `device` (`/dev/sda1`,
/// `/dev/nvme0n1p1`, `/dev/mmcblk0p1`).
pub fn partition_path(device: &str, number: u32) -> String {
    let needs_p = device.chars().last().is_some_and(|c| c.is_ascii_digit());
    if needs_p {
        format!("{device}p{number}")
    } else {
        format!("{device}{number}")
    }
}

impl DiskPlan {
    /// Plans a GPT layout: boot partition (EFI 512 MiB or BIOS boot 1 MiB),
    /// optional swap, and root using the rest of the disk.
    pub fn new(
        device: &str,
        disk_bytes: u64,
        firmware: Firmware,
        swap_mib: Option<u64>,
        root_fs: RootFs,
    ) -> Result<Self, InstallError> {
        validate_device(device)?;
        if disk_bytes < MIN_DISK_BYTES {
            return err(format!(
                "the disk is {} MiB; at least {} MiB are needed",
                disk_bytes / MIB,
                MIN_DISK_BYTES / MIB
            ));
        }
        let swap = swap_mib.filter(|&mib| mib > 0);
        if let Some(mib) = swap {
            if mib > 64 * 1024 {
                return err("swap larger than 64 GiB is not supported");
            }
        }
        let boot = match firmware {
            Firmware::Uefi => (Role::Efi, 512),
            Firmware::Bios => (Role::BiosBoot, 1),
        };
        let reserved = 1 + boot.1 + swap.unwrap_or(0); // 1 MiB alignment gap at the start
        let disk_mib = disk_bytes / MIB;
        if disk_mib < reserved + 4 * 1024 {
            return err(
                "not enough room for a root partition of at least 4 GiB after boot and swap",
            );
        }
        let mut partitions = vec![Partition {
            number: 1,
            role: boot.0,
            size_mib: Some(boot.1),
        }];
        if let Some(mib) = swap {
            partitions.push(Partition {
                number: 2,
                role: Role::Swap,
                size_mib: Some(mib),
            });
        }
        let root_number = partitions.len() as u32 + 1;
        partitions.push(Partition {
            number: root_number,
            role: Role::Root,
            size_mib: None,
        });
        Ok(Self {
            device: device.to_string(),
            firmware,
            root_fs,
            partitions,
        })
    }

    /// The partition with a given role.
    pub fn partition(&self, role: Role) -> Option<&Partition> {
        self.partitions.iter().find(|p| p.role == role)
    }

    /// Device path of the partition with a given role.
    pub fn device_of(&self, role: Role) -> Option<String> {
        self.partition(role)
            .map(|p| partition_path(&self.device, p.number))
    }

    /// Script for `sfdisk <device>`. Applying it **erases the disk**.
    pub fn render_sfdisk(&self) -> String {
        let mut script = String::from("label: gpt\nunit: sectors\n\n");
        for partition in &self.partitions {
            let type_guid = match partition.role {
                Role::Efi => GPT_EFI,
                Role::BiosBoot => GPT_BIOS_BOOT,
                Role::Swap => GPT_SWAP,
                Role::Root => GPT_LINUX,
            };
            // 1 MiB = 2048 sectors of 512 bytes; the first partition starts at 1 MiB.
            let start = if partition.number == 1 {
                "start=2048, "
            } else {
                ""
            };
            match partition.size_mib {
                Some(mib) => {
                    script.push_str(&format!("{start}size={}, type={type_guid}\n", mib * 2048))
                }
                None => script.push_str(&format!("{start}type={type_guid}\n")),
            }
        }
        script
    }

    /// `fstab` text. `uuid_of` gives the file system UUID of a partition
    /// role (known only after formatting).
    pub fn render_fstab(
        &self,
        uuid_of: &dyn Fn(Role) -> Option<String>,
    ) -> Result<String, InstallError> {
        let mut out = String::from(
            "# /etc/fstab: static file system information (generated by the AyanamiOS installer)\n",
        );
        for partition in &self.partitions {
            if partition.role == Role::BiosBoot {
                continue; // has no file system
            }
            let uuid = uuid_of(partition.role)
                .filter(|u| {
                    !u.is_empty() && u.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                })
                .ok_or_else(|| {
                    InstallError(format!("missing or invalid UUID for {:?}", partition.role))
                })?;
            match partition.role {
                Role::Efi => out.push_str(&format!("UUID={uuid} /boot/efi vfat umask=0077 0 1\n")),
                Role::Swap => out.push_str(&format!("UUID={uuid} none swap sw 0 0\n")),
                Role::Root => out.push_str(&format!(
                    "UUID={uuid} / {} errors=remount-ro 0 1\n",
                    self.root_fs.as_str()
                )),
                Role::BiosBoot => {}
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * MIB;

    #[test]
    fn device_paths_are_validated() {
        for ok in [
            "/dev/sda",
            "/dev/vdb",
            "/dev/nvme0n1",
            "/dev/mmcblk0",
            "/dev/hdc",
        ] {
            assert!(validate_device(ok).is_ok(), "{ok}");
        }
        for bad in [
            "/dev/sda1",
            "/dev/nvme0n1p1",
            "/dev/mmcblk0p2",
            "sda",
            "/dev/",
            "/dev/null",
            "/dev/sda; rm",
            "/etc/passwd",
            "/dev/../etc/x",
            "/dev/loop0",
        ] {
            assert!(validate_device(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn partition_paths_follow_kernel_naming() {
        assert_eq!(partition_path("/dev/sda", 2), "/dev/sda2");
        assert_eq!(partition_path("/dev/nvme0n1", 1), "/dev/nvme0n1p1");
        assert_eq!(partition_path("/dev/mmcblk0", 3), "/dev/mmcblk0p3");
    }

    #[test]
    fn uefi_plan_with_swap() {
        let plan = DiskPlan::new(
            "/dev/nvme0n1",
            100 * GIB,
            Firmware::Uefi,
            Some(4096),
            RootFs::Ext4,
        )
        .expect("plan");
        let roles: Vec<Role> = plan.partitions.iter().map(|p| p.role).collect();
        assert_eq!(roles, vec![Role::Efi, Role::Swap, Role::Root]);
        assert_eq!(
            plan.device_of(Role::Root).as_deref(),
            Some("/dev/nvme0n1p3")
        );
        assert_eq!(
            plan.render_sfdisk(),
            "label: gpt\nunit: sectors\n\n\
             start=2048, size=1048576, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B\n\
             size=8388608, type=0657FD6D-A4AB-43C4-84E5-0933C84B4F4F\n\
             type=0FC63DAF-8483-4772-8E79-3D69D8477DE4\n"
        );
    }

    #[test]
    fn bios_plan_without_swap() {
        let plan =
            DiskPlan::new("/dev/sda", 20 * GIB, Firmware::Bios, None, RootFs::Btrfs).expect("plan");
        assert_eq!(plan.partitions.len(), 2);
        assert_eq!(
            plan.partition(Role::BiosBoot).and_then(|p| p.size_mib),
            Some(1)
        );
        assert!(plan
            .render_sfdisk()
            .contains("size=2048, type=21686148-6449-6E6F-744E-656564454649"));
        assert!(
            DiskPlan::new("/dev/sda", 20 * GIB, Firmware::Bios, Some(0), RootFs::Ext4)
                .expect("zero swap")
                .partition(Role::Swap)
                .is_none()
        );
    }

    #[test]
    fn small_disks_and_bad_swap_are_rejected() {
        assert!(DiskPlan::new("/dev/sda", 4 * GIB, Firmware::Uefi, None, RootFs::Ext4).is_err());
        assert!(DiskPlan::new(
            "/dev/sda",
            8 * GIB,
            Firmware::Uefi,
            Some(8 * 1024),
            RootFs::Ext4
        )
        .is_err());
        assert!(DiskPlan::new(
            "/dev/sda",
            500 * GIB,
            Firmware::Uefi,
            Some(100 * 1024),
            RootFs::Ext4
        )
        .is_err());
        assert!(DiskPlan::new("/dev/sda1", 50 * GIB, Firmware::Uefi, None, RootFs::Ext4).is_err());
    }

    #[test]
    fn fstab_uses_uuids_and_skips_the_bios_boot_partition() {
        let plan = DiskPlan::new(
            "/dev/sda",
            50 * GIB,
            Firmware::Uefi,
            Some(2048),
            RootFs::Ext4,
        )
        .expect("plan");
        let uuids = |role: Role| match role {
            Role::Efi => Some("ABCD-1234".to_string()),
            Role::Swap => Some("11111111-2222-3333-4444-555555555555".to_string()),
            Role::Root => Some("66666666-7777-8888-9999-000000000000".to_string()),
            Role::BiosBoot => None,
        };
        let fstab = plan.render_fstab(&uuids).expect("fstab");
        assert!(fstab.contains("UUID=ABCD-1234 /boot/efi vfat umask=0077 0 1\n"));
        assert!(fstab.contains("none swap sw 0 0\n"));
        assert!(fstab.contains("/ ext4 errors=remount-ro 0 1\n"));

        let bios =
            DiskPlan::new("/dev/sda", 50 * GIB, Firmware::Bios, None, RootFs::Ext4).expect("plan");
        let only_root = |role: Role| (role == Role::Root).then(|| "aaaa-bbbb".to_string());
        assert_eq!(
            bios.render_fstab(&only_root)
                .expect("fstab")
                .lines()
                .count(),
            2
        );

        assert!(plan.render_fstab(&|_| None).is_err());
        assert!(plan.render_fstab(&|_| Some("x y\nz".to_string())).is_err());
    }
}
