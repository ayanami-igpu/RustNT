# Installer

`rustnt-installer` plans a Debian-based installation. `rustnt-install` is a
terminal wizard on top of it.

```
cargo run -p rustnt-installer --bin rustnt-install -- --out plan.sh
```

## Next, next, next

Every page has a working default, so pressing Enter all the way through is a
valid install. Only two things are never defaulted, on purpose:

1. a password (at least 8 characters, entered twice)
2. a tick confirming that the selected disk will be erased

Defaults: `en_US.UTF-8`, `UTC`, `us` keyboard, host `ayanami`, user `user`,
the largest internal disk, ext4, 2 GiB swap, UEFI or BIOS as detected.

## Choices

| Choice | Default | Notes |
|---|---|---|
| Kernel: Default | yes | Debian stable's kernel. Recent enough for Wine esync/fsync (Linux 5.16+). |
| Kernel: Latest | | `stable-backports`, for very new hardware. |
| Kernel: Real-time | | `linux-image-rt-amd64`, for audio. |
| Firefox | yes | Debian's `firefox-esr`. |
| Google Chrome | no | Proprietary, from Google's apt repository. |
| Wine | yes | Enables i386, installs `wine wine64 libwine wine32:i386 winetricks dxvk` and Vulkan drivers. |
| NVIDIA driver | only if an NVIDIA GPU is detected | Proprietary (`non-free`). |
| Wi-Fi/hardware firmware | yes | `non-free-firmware`. |
| Bluetooth, printing | no | `bluez`, `cups`. |

`contrib`, `non-free` and `non-free-firmware` are enabled in the target's apt
sources only when a choice needs them.

## What this is not

- The kernel is Debian's. AyanamiOS has no kernel of its own.
- By default the wizard **plans only**: it writes a reviewable shell script.
  With `--run` (root only) it executes the plan through `exec.rs` after you type
  the disk's device path. The executor feeds the partition table to `sfdisk`,
  writes `fstab` with UUIDs from `blkid`, and sets the password through
  `chpasswd` on standard input. Its sequencing is tested with a fake runner;
  **it has never been run on a real disk or in a VM**, so try it in a VM first.
- The Chrome signing key is downloaded during installation; the installer does
  not verify its fingerprint offline.
- The password is never in the plan or the script. With `--run` it goes to
  `chpasswd` on standard input; with the script alone, set it afterwards with
  `chroot /mnt/rustnt-target passwd <user>`.
- The base install also adds `sudo`, `locales` and `network-manager`, and writes
  the keyboard layout to `/etc/default/keyboard`.
- There is no graphical wizard yet; `wizard.rs` is the page state machine a GUI
  would drive.

## Graphical preview

`rustnt-install-preview` renders all eight wizard pages to PNG with the
software renderer, from the same `Wizard` state (see `docs/screenshots/installer-*.png`).
It is a picture of the graphical wizard, not an interactive one: there is no
window system or input handling yet.
