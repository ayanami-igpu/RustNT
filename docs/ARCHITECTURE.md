# AyanamiOS (RustNT) — Technical Architecture

Status: Phase 1 (Foundation). This document describes the target architecture
and marks what is implemented today versus planned.

## 1. Ground rules

1. **The kernel is Linux.** AyanamiOS does not contain its own kernel. Kernel
   work is limited to configuration, packaging and (later) patches carried
   against upstream. Everything above the kernel ABI is ours.
2. **Rust is the primary language.** Python is optional and limited to
   tooling (diagnostics, automation, developer utilities). No core service
   depends on Python.
3. **No claim without implementation and tests.** A component is marked
   *Implemented* only when it compiles and has passing tests.
4. **Identity is never auto-filled.** See section 2.
5. **Compatibility is best effort.** Wine/Proton are not a full Windows;
   Termux is not a native Android boot. See `COMPATIBILITY.md`.

## 2. Identity and placeholders

`identity.toml` is the single source of truth for name, codename, developer
URL and version. It also contains placeholders that the project owner has not
decided yet:

| Placeholder | Meaning | Behavior while unresolved |
|---|---|---|
| `{PACKAGE_EXTENSION}` | File extension of the native package format | `Identity::package_extension()` returns `UnresolvedPlaceholder`; package building must refuse to run |
| `{PROJECT_ROOT}` | Name of the project root directory | Informational only; the repository root is used |
| `{AYANAMI_CUSTOM_LICENSE_TERMS}` | Terms of the Ayanami IGPU custom license in `LICENSE-AYANAMI` | Apache-2.0 in `LICENSE` is in force; the custom terms are not yet defined |

Crate versions are `0.0.0` because Cargo requires three components; the OS
version `0.0` lives in `identity.toml`.

## 3. Layer model

```
+-----------------------------------------------------------+
| Applications: file manager, terminal, monitor, app store  |  ours (Rust)
+-----------------------------------------------------------+
| Desktop environment: shell, taskbar, dock, launcher,      |  ours (Rust)
| settings, notifications, lock screen, login manager       |
+-----------------------------------------------------------+
| Window manager / Wayland compositor, input, graphics      |  ours (Rust), uses DRM/KMS,
|                                                           |  libinput, Vulkan/GL
+-----------------------------------------------------------+
| Application runtime, package manager, sandbox, security   |  ours (Rust)
+-----------------------------------------------------------+
| System services: supervisor/init, logging, networking     |  ours (Rust) + existing
|                                                           |  daemons where sensible
+-----------------------------------------------------------+
| Compatibility: Wine/Proton/DXVK/VKD3D (Windows),          |  integrated, not written by us
| Termux/proot (Android host)                               |
+-----------------------------------------------------------+
| Hardware abstraction: udev, libinput, Mesa, ALSA/Pipewire,|  existing userspace stack
| NetworkManager/iwd, firmware                              |
+-----------------------------------------------------------+
| Linux kernel                                              |  upstream, NOT ours
+-----------------------------------------------------------+
```

Boundaries:

- **Kernel**: upstream Linux. Interface is syscalls, `/proc`, `/sys`, DRM.
- **Hardware abstraction**: we use existing userspace (udev, libinput, Mesa,
  PipeWire). Writing our own drivers is out of scope.
- **Userspace system layer**: Rust crates under `core/`.
- **Desktop environment**: Rust crates under `desktop/` (Phase 2).
- **Compatibility layer**: separate crates under `compatibility/` (Phase 4).
  They orchestrate external projects; they do not reimplement them.

## 4. Component map

| Area | Crate / path | Status |
|---|---|---|
| Configuration format | `core/config` | Implemented |
| Identity | `core/identity` | Implemented |
| Memory stats and pressure policy | `core/memory` | Implemented |
| Process inspection | `core/process` | Implemented |
| System info, logging | `core/system` | Implemented |
| Checksums, permissions, sandbox profiles | `core/security` | Implemented (signatures: Phase 6) |
| Service definitions, ordering, supervisor | `core/services` | Implemented (not yet PID 1) |
| Package versions, manifest, index, resolver, installed DB | `package-manager` | Implemented (archive format: Phase 3) |
| CLI | `core/cli` | Implemented |
| Networking | `core/networking` | Planned (Phase 6; likely wraps NetworkManager/iwd) |
| Graphics, compositor, shell, apps | `graphics/`, `desktop/`, `applications/` | Planned (Phases 2–3) |
| Windows compatibility | `compatibility/windows` | Planned (Phase 4) |
| Android/Termux | `compatibility/android` | Planned (Phase 4) |
| Installer, ISO | `installer/` | Planned (Phase 7) |

Directories for planned components are created when work on them starts.

## 5. Technology decisions

| Topic | Decision | Notes |
|---|---|---|
| Phase 1 dependencies | None (std only) | Builds offline; each later dependency must be justified |
| Config format | TOML subset (own parser) | Replace with `toml` + `serde` once registry access is part of the build |
| Local database | Flat-file store now; SQLite later | `InstalledDatabase` API is designed so the backend can change |
| Async | Tokio, only in services that multiplex I/O | Not used in Phase 1 |
| Compositor | Evaluate `smithay` (Rust Wayland compositor library) in a Phase 2 spike | Alternative: wlroots bindings |
| UI toolkit for shell | Evaluate Iced vs egui vs GTK4 in a Phase 2 spike | Criteria: startup time, memory, wgpu/Vulkan, theming |
| Init | Phase 1 provides a supervisor library; PID 1 decision in Phase 7 | Options: own init, or run on top of systemd/runit |
| Base distribution for the ISO | Debian | Decided by the project owner. Image build (debootstrap/live-build) in Phase 7; native packages stay separate from `.deb` and a `.deb` importer is a Phase 3 candidate |

## 6. Package system

- Native package extension: `{PACKAGE_EXTENSION}` (unresolved).
- Manifest (TOML subset): name, version, description, architecture,
  dependencies with version requirements, requested permissions.
- Version requirements: `=`, `>`, `>=`, `<`, `<=`, `^`, `~`, comma-separated
  conjunctions, `*`. A bare version means exact match. Pre-release tags are
  not supported yet.
- Repository index: one section per `name@version` with checksum and size.
- Resolver: backtracking, highest version first, installed packages preferred
  when they satisfy a requirement. Worst case is exponential; acceptable for
  repositories of the expected size and documented as a limit.
- Installed database: per-package version, dependency list, file list.
  Removal is refused while another installed package depends on the target.
- Planned (Phase 3): archive container, install/remove transactions, update
  flow, signature verification (Ed25519, needs an external crate), and a
  compatibility importer for existing Linux package formats.

## 7. Security model

Implemented in Phase 1:

- SHA-256 (std-only implementation verified against standard test vectors)
  and constant-time comparison for package verification.
- Capability model: each app declares requested capabilities; the user grants
  a subset; the effective set is the intersection.
- Sandbox profile generation for **bubblewrap**: deny-by-default
  filesystem, namespaces unshared, network only with the `network` capability,
  paths validated (absolute, no `..`).

Planned (Phase 6): signature verification, seccomp filters, portal-style
access for camera/microphone/devices, user accounts and authentication,
secure configuration storage, update verification. Apps never run as root by
default.

Limits to be aware of: bubblewrap needs unprivileged user namespaces, which
some distributions disable. It does not work under proot (Android Mode B).

## 8. Performance strategy

- Release profile: `opt-level = 3`, fat LTO, one codegen unit, `panic = abort`,
  stripped symbols.
- Phase 1 reads `/proc` directly with bounded allocations and no background
  threads.
- Targets are set once measurements exist (Phase 5): cold start of the shell,
  idle RSS of each service, frame times. No number is claimed before it is
  measured.
- Rule: no feature is added to the UI thread if it can block.

## 9. Testing strategy

- Unit tests in each crate; parsers are tested against fixed inputs and the
  process reader against a fake `/proc` tree.
- Supervisor tests spawn real child processes (`sh`) on Unix.
- CI runs `fmt`, `clippy -D warnings` and `test` (`scripts/check.sh`).
- Integration tests across crates start in Phase 3 when the first end-to-end
  flows exist (install a package, launch an app).

## 10. Known limitations of Phase 1

- Nothing boots or renders yet; there is no GUI.
- The supervisor kills services with `SIGKILL` (`Child::kill`). Graceful
  `SIGTERM` needs a syscall wrapper crate and is planned with PID 1 work.
- Package signatures are not verified yet; only checksums are.
- Linux-only code (`/proc`) returns errors on other platforms; it is not
  portable by design.
