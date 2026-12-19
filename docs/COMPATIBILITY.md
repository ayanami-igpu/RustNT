# Compatibility Layers

Neither layer is complete or universal. This document states the design and
its limits.

## Windows applications

### Approach

AyanamiOS orchestrates existing projects; it does not reimplement Windows.

| Need | Technology |
|---|---|
| Win32 API, PE loading, `.exe` | Wine (64-bit prefixes by default) |
| `.msi` installers | `wine msiexec /i` |
| Game-oriented builds | Proton / Proton-GE as an alternative runner |
| Direct3D 9/10/11 to Vulkan | DXVK |
| Direct3D 12 to Vulkan | VKD3D-Proton |
| Runtime dependencies (vcrun, fonts, .NET) | Winetricks verbs, with caching and checksums |
| .NET Framework apps | Wine Mono or Microsoft runtime via Winetricks; per-app |

Crate `rustnt-compat` (`compat/`, Phase 4) implements the planning and
command-building parts below. It prepares and describes launches; it does not
ship Wine, and no compatibility ratings are shipped yet (the database starts
empty and is filled from real tests):

- **Runner discovery**: system Wine, bundled Wine, Proton builds.
- **Prefix manager**: one isolated prefix per application under the user data
  directory, with its own environment configuration.
- **Launch builder**: constructs the environment (`WINEPREFIX`, `WINEARCH`,
  DLL overrides, DXVK/VKD3D settings) and wraps launch in the app sandbox.
- **Dependency manager**: declarative list of verbs per app; idempotent.
- **Compatibility database**: per-application rating and known workarounds,
  shown in the app store and in the Windows launcher.
- **VM fallback**: QEMU/KVM with a user-supplied Windows installation for apps
  that do not work under Wine. Requires hardware virtualization and a valid
  Windows license; AyanamiOS does not distribute Windows.

### What will not work

- Applications that need Windows kernel drivers.
- Many anti-cheat and DRM systems.
- Software depending on Windows-only services or shell integration.
- Some Windows 11-only APIs; Windows 11 apps work only as far as Wine
  implements the APIs they use.
- On ARM64 hosts, x86 applications additionally need an emulator layer
  (for example FEX or Box64) and performance drops.

Windows 10/11 support is therefore described as "supported where Wine/Proton
can run the application", never as a guarantee.

## Android (Termux)

Two separate targets with different capabilities.

### Mode A: Android Compatibility Mode (Termux, no root)

- Runs natively in Termux using Bionic libc. The `rustnt` CLI, package
  manager and configuration tools build with the Termux Rust toolchain.
- Python is available through Termux packages for optional tooling.
- Optional graphical session via Termux:X11.
- Constraints: Android restricts `/proc` for apps (other processes are not
  visible, `/proc/stat` is often unreadable), so `rustnt ps` and CPU
  statistics are limited. There is no systemd, no bubblewrap sandbox, and no
  direct hardware access.

### Mode B: Linux Desktop Environment Mode (proot-distro)

- A Linux userspace (for example an ARM64 Debian) runs through proot, with
  the desktop displayed via Termux:X11.
- proot emulates filesystem calls with ptrace: slower file operations, no real
  namespaces (so no bubblewrap), no systemd, no kernel features.
- GPU acceleration depends on the device; Vulkan/OpenGL hardware acceleration
  is often unavailable and software rendering is the baseline.
- Android 12+ may kill background child processes unless the user adjusts
  system settings.

### Installer (Phase 7)

The Android installer detects architecture (`aarch64`, `armv7l`, `x86_64`),
checks Termux version and storage permission, installs dependencies, and
selects Mode A or B. It does not require root and does not modify the
bootloader.

### Not supported

Booting AyanamiOS as the native operating system of an Android device needs
an unlocked bootloader and a device-specific kernel and drivers. That is
outside this project's scope.

## Implementation status (Phase 4)

Done and tested in `compat/` (no external dependencies, nothing executes Wine):

- `pe`: reads machine type, subsystem and DLL flag from a PE header.
- `prefix`: prefix store with metadata, name validation, launch environment
  (`WINEPREFIX`, `WINEARCH`, `WINEESYNC`, DXVK/VKD3D DLL overrides). Removing a
  prefix only works on directories that carry the store's metadata file.
- `runner`: finds `wine64`/`wine` in `PATH`, parses `wine --version`, builds
  Wine and Proton launch commands and validated winetricks commands.
- `compatdb`: database format and lookup by executable name.
- `advisor`: Wine, Proton or VM decision; unknown programs get a "may not
  work" warning, known-bad programs go to a VM, and the answer is
  "unsupported" when nothing suitable is installed.
- `termux`: Termux detection, architecture mapping, Mode A and Mode B setup
  plans and quoted scripts, X11 launcher script for Mode B.

Not done: running the commands, downloading Wine/Proton/DXVK, the QEMU/KVM VM
manager, the sandbox wrapper around launches, and the ARM emulation layer
(FEX/Box64). These need external programs and real hardware tests.
