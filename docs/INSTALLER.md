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
- The wizard **plans only**. It writes a reviewable shell script and never
  partitions or installs. Running that script as root from a live system is a
  manual step, and the installer plan has not been run on real hardware.
- The Chrome signing key is downloaded during installation; the installer does
  not verify its fingerprint offline.
- The password is never in the plan. Set it afterwards with
  `chroot /mnt/rustnt-target passwd <user>`.
- There is no graphical wizard yet; `wizard.rs` is the page state machine a GUI
  would drive.
