# Roadmap

| Phase | Scope | Status |
|---|---|---|
| 1. Foundation | Architecture, workspace, config, identity, memory, process, system, security primitives, services, package manager core, CLI | Done: builds, `clippy -D warnings` and `fmt --check` clean, 116 tests passing (unit + CLI integration) |
| 2. Desktop environment | Compositor/window manager spike, shell, taskbar, dock, launcher, settings, notifications, lock screen, virtual desktops | Not started |
| 3. Native applications | File manager, terminal, system monitor, app store; package archive format and install transactions | Not started |
| 4. Compatibility | Windows layer (Wine/Proton/DXVK/VKD3D, prefixes, dependency manager, compatibility DB, VM fallback); Android Termux modes | Not started |
| 5. Performance | Benchmarks, profiling, memory and rendering optimization | Not started |
| 6. Security and stability | Signatures, sandbox enforcement, accounts, networking, crash reporting | Not started |
| 7. Distribution | Base distro decision, installer, bootable ISO, Android installer, release docs | Not started |

## Decisions needed from the project owner

Decided:

- License: Apache-2.0 plus the Ayanami IGPU custom license (`LICENSE`,
  `LICENSE-AYANAMI`).
- Base distribution: Debian.

Still open:

1. `{PACKAGE_EXTENSION}` — the native package file extension.
2. The text of the Ayanami IGPU custom license (`{AYANAMI_CUSTOM_LICENSE_TERMS}`).
3. Whether to allow external crates (serde, tokio, toml, rusqlite, smithay)
   once the build environment has registry access.

## Next step

Phase 2 starts with two time-boxed spikes: compositor library choice
(smithay vs wlroots) and UI toolkit choice (Iced vs egui vs GTK4), judged by
startup time, idle memory and theming support.
