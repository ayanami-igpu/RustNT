# AyanamiOS (RustNT)

- **Codename:** RustNT
- **Developer:** https://github.com/ayanami-igpu
- **Version:** 0.0 (Phase 1: Foundation)

AyanamiOS is a Linux-based operating system distribution with a custom
desktop environment and system services written in Rust. It uses the **Linux
kernel**; it does not ship its own kernel. Windows applications run through a
compatibility layer (Wine/Proton), and the userspace can run on Android through
Termux.

## Current status

Phase 1 (Foundation) only. Nothing in this repository boots yet. What exists:

| Crate | Path | Purpose |
|---|---|---|
| `rustnt-config` | `core/config` | TOML-subset parser/writer used by every component |
| `rustnt-identity` | `core/identity` | OS identity and placeholder handling |
| `rustnt-memory` | `core/memory` | `/proc/meminfo` parsing, memory pressure policy |
| `rustnt-process` | `core/process` | `/proc` process listing |
| `rustnt-system` | `core/system` | System info, CPU times, logging |
| `rustnt-security` | `core/security` | SHA-256, permissions, bubblewrap sandbox profiles |
| `rustnt-services` | `core/services` | Service definitions, start ordering, supervisor |
| `rustnt-pkg` | `package-manager` | Versions, manifests, repository index, resolver, installed DB |
| `rustnt-cli` | `core/cli` | The `rustnt` command-line tool |
| `rustnt-testutil` | `core/testutil` | Test-only helpers |

The desktop environment, window manager, applications, compatibility layers
and installer are planned for later phases. See [docs/ROADMAP.md](docs/ROADMAP.md).

## Placeholders

`identity.toml` holds the project identity. Values like `{PACKAGE_EXTENSION}`
and `{PROJECT_ROOT}` are **unresolved placeholders** and are never filled in
automatically. The repository root is the directory containing this file.

## Build

```sh
cargo build --workspace
cargo test --workspace
cargo run -p rustnt-cli -- identity
```

Phase 1 crates have no external dependencies, so they build offline.

## License and base distribution

- License: Apache-2.0 (`LICENSE`) plus the Ayanami IGPU custom license
  (`LICENSE-AYANAMI`, terms still to be supplied by the owner).
- Base distribution for the bootable image: Debian (decided; the image build
  is planned for Phase 7).

## Documentation

- [Architecture](docs/ARCHITECTURE.md)
- [Roadmap](docs/ROADMAP.md)
- [Windows and Android compatibility](docs/COMPATIBILITY.md)
- [Development guide](docs/DEVELOPMENT.md)
