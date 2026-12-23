# AyanamiOS (RustNT)

- **Codename:** RustNT
- **Developer:** https://github.com/ayanami-igpu
- **Version:** 0.0 (Phase 7 in progress)

AyanamiOS is a Linux-based operating system distribution with a custom
desktop environment and system services written in Rust. It uses the **Linux
kernel**; it does not ship its own kernel. Windows applications run through a
compatibility layer (Wine/Proton), and the userspace can run on Android through
Termux.

## Current status

Phases 1 to 7 exist as tested logic libraries. Nothing in this repository boots or draws a window yet. What exists:

| Crate | Path | Purpose |
|---|---|---|
| `rustnt-config` | `core/config` | TOML-subset parser/writer used by every component |
| `rustnt-identity` | `core/identity` | OS identity and placeholder handling |
| `rustnt-memory` | `core/memory` | `/proc/meminfo` parsing, memory pressure policy |
| `rustnt-process` | `core/process` | `/proc` process listing |
| `rustnt-system` | `core/system` | System info, CPU times, logging |
| `rustnt-security` | `core/security` | Hashes, Ed25519 verification, keyring, permissions, sandbox profiles, passwords, firewall, crash reports |
| `rustnt-services` | `core/services` | Service definitions, start ordering, supervisor |
| `rustnt-pkg` | `package-manager` | Versions, manifests, repository index, resolver, installed DB |
| `rustnt-cli` | `core/cli` | The `rustnt` command-line tool |
| `rustnt-testutil` | `core/testutil` | Test-only helpers |
| `rustnt-theme` | `desktop/theme` | Light/dark themes, WCAG contrast validation |
| `rustnt-settings` | `desktop/settings` | Typed settings schema and storage |
| `rustnt-wm` | `desktop/window-manager` | Windows, snap zones, virtual desktops, overview |
| `rustnt-launcher` | `desktop/launcher` | `.desktop` parsing, categories, fuzzy search |
| `rustnt-shell` | `desktop/shell` | Taskbar, dock, start menu, notifications, quick settings, lock screen |
| `rustnt-files` | `apps/file-manager` | Listing, copy/move, trash, search |
| `rustnt-monitor` | `apps/system-monitor` | CPU, memory and process sampling |
| `rustnt-terminal` | `apps/terminal` | VT parser and screen buffer |
| `rustnt-compat` | `compat` | Wine/Proton planning, prefixes, compatibility DB, Termux setup |
| `rustnt-nt` | `nt` | NT compatibility core: PE loader, NTSTATUS, object manager, process model, registry engine, hybrid execution planner ([docs/NTCOMPAT.md](docs/NTCOMPAT.md)) |
| `rustnt-bench` | `perf` | Benchmark harness with baseline comparison |
| `rustnt-render` | `render` | Software renderer and PNG desktop preview |
| `rustnt-installer` | `installer` | Disk layout, system settings and install plans (no disk access) |

Windows `.exe` support is staged: `rustnt nt info` analyses a PE image
(machine, subsystem, imports, checksum) and `rustnt nt plan` picks a
backend — the built-in Rust loader path when the environment can serve
the imports, Wine otherwise — and wraps the launch in an audited sandbox.
See [docs/NTCOMPAT.md](docs/NTCOMPAT.md).

The compositor input/display bridge, the app store and a bootable image are not done yet; the render crate now has a real compositing layer (`render/src/compositor.rs`) that blends per-window buffers with opacity, z-order and damage regions. `docs/RENDERING.md` explains the software renderer and shows how to produce a desktop screenshot.

| Desktop (dark, Explorer-style Files + macOS-style Settings) | ![AyanamiOS desktop preview (dark)](docs/screenshots/desktop-dark.png?v=2) |
| Settings (macOS System Settings pane, dark) | ![AyanamiOS settings preview (dark)](docs/screenshots/settings-dark.png?v=2) |

See [docs/ROADMAP.md](docs/ROADMAP.md), [docs/DESKTOP.md](docs/DESKTOP.md) and [docs/RENDERING.md](docs/RENDERING.md) for the desktop architecture, and [docs/screenshots/](docs/screenshots) for the full gallery (light variants and installer pages included).

## Placeholders

`identity.toml` holds the project identity. Values like `{PACKAGE_EXTENSION}`
and `{PROJECT_ROOT}` are **unresolved placeholders** and are never filled in
automatically. The repository root is the directory containing this file.

## Build

```sh
cargo build --workspace
cargo test --workspace
cargo run -p rustnt-cli -- identity
cargo run -p rustnt-cli -- nt info game.exe
cargo run -p rustnt-cli -- nt plan game.exe -fullscreen
```

These crates have no external dependencies, so they build offline.

## License and base distribution

- License: Apache-2.0 (`LICENSE`) plus the Ayanami IGPU custom license
  (`LICENSE-AYANAMI`, v1.0, with `NOTICE`).
- Base distribution for the bootable image: Debian (decided; the image build
  is planned for Phase 7).

## Documentation

- [Architecture](docs/ARCHITECTURE.md)
- [Roadmap](docs/ROADMAP.md)
- [Windows and Android compatibility](docs/COMPATIBILITY.md)
- [NT compatibility core](docs/NTCOMPAT.md)
- [Development guide](docs/DEVELOPMENT.md)

## Installer

A next-next-next setup wizard with kernel, Firefox, Chrome, Wine and driver choices: see [docs/INSTALLER.md](docs/INSTALLER.md).
