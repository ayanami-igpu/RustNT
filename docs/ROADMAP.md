# Roadmap

| Phase | Scope | Status |
|---|---|---|
| 1. Foundation | Architecture, workspace, config, identity, memory, process, system, security primitives, services, package manager core, CLI | Done: builds, `clippy -D warnings` and `fmt --check` clean, 116 tests passing (unit + CLI integration) |
| 2. Desktop environment | Compositor/window manager spike, shell, taskbar, dock, launcher, settings, notifications, lock screen, virtual desktops | Logic layer done and tested; software renderer produces desktop frames (`docs/RENDERING.md`); compositing layer with per-window buffers, opacity, z-order and damage regions added (`render/src/compositor.rs`); display/input bridge not started |
| 3. Native applications | File manager, terminal, system monitor, app store; package archive format and install transactions | Engines for file manager, system monitor and terminal done and tested (no UI, no PTY); app store and package archive format not started |
| 4. Compatibility | Windows layer (Wine/Proton/DXVK/VKD3D, prefixes, dependency manager, compatibility DB, VM fallback); Android Termux modes | `rustnt-nt` added (`docs/NTCOMPAT.md`): PE32/PE32+ loader, NTSTATUS, object manager, process model, registry engine with overlay — 50% ported from the NT 4.0 algorithms, 50% original design; hybrid planner chooses the native loader path or Wine and wraps launches in an audited sandbox (`rustnt nt info` / `rustnt nt plan`); actual Wine execution and the native syscall backend not started |
| 5. Performance | Benchmarks, profiling, memory and rendering optimization | Benchmark harness with baselines done (`perf/`, `docs/PERFORMANCE.md`); profiling and rendering optimization wait for a renderer |
| 6. Security and stability | Signatures, sandbox enforcement, accounts, networking, crash reporting | Ed25519 verification and keyring, SHA-512, firewall ruleset generation, crash reports done and tested (`docs/SECURITY.md`); NT launch audit added (`SandboxProfile::audit_for_nt_process`: no writable root, no escaping binds, no credential-store exposure) and enforced by the execution planner; package-manager integration and real sandbox execution not done |
| 7. Distribution | Base distro decision, installer, bootable ISO, Android installer, release docs | Base distro decided (Debian). Installer planning crate, live-build config and release docs written; the ISO build now installs the userspace into the chroot (userspace hook, os-release override, Rust toolchain in the package list, artifact reporting in `dist/build-iso.sh`); no ISO built or booted yet (`docs/RELEASING.md`) |

## Decisions needed from the project owner

Decided:

- License: Apache-2.0 plus the Ayanami IGPU Custom License v1.0 (`LICENSE`,
  `LICENSE-AYANAMI`, `NOTICE`).
- Base distribution: Debian.

Still open:

1. `{PACKAGE_EXTENSION}` — the native package file extension.
2. Whether to allow external crates (serde, tokio, toml, rusqlite, smithay)
   once the build environment has registry access.

## Phase 2 status

Done and tested (logic layer, no pixels yet): themes with WCAG contrast
validation, typed settings, window manager (snap zones, virtual desktops,
overview layout), launcher (desktop entries, fuzzy search), accounts with
PBKDF2 passwords, and shell models (taskbar, dock, start menu, notifications,
quick settings, lock screen and login manager). See `docs/DESKTOP.md`.

Not done: the compositor and renderer, file manager, settings UI, app store.

## Next step

Two time-boxed spikes: compositor library choice (smithay vs wlroots) and UI
toolkit choice (Iced vs egui vs GTK4), judged by startup time, idle memory and
theming support.
