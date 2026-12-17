# Development Guide

## Requirements

- Rust stable (edition 2021, Cargo with workspace lints support, 1.74+)
- Linux for running anything that reads `/proc`
- `sh` (used by supervisor tests)

## Commands

```sh
cargo build --workspace
cargo test --workspace
scripts/check.sh            # fmt + clippy -D warnings + tests
cargo run -p rustnt-cli -- help
```

## Conventions

- All source code, comments, documentation, error messages, CLI output and
  configuration keys are in English.
- `unsafe` is forbidden workspace-wide (`unsafe_code = "forbid"`).
- Each crate has one responsibility; shared parsing lives in `rustnt-config`.
- Public errors implement `std::error::Error` and carry context (path, key,
  line).
- Parsers take `&str` and return typed values so they can be tested without
  touching the filesystem. Filesystem wrappers are thin.
- Tests that need files use `rustnt-testutil::TempDir`.
- No stubs: a function either works and is tested, or it does not exist yet.

## Adding a crate

1. Create the directory with a real reason to exist.
2. Add it to `members` and `[workspace.dependencies]` in the root `Cargo.toml`.
3. Inherit `version`, `edition`, `publish` and `[lints]` from the workspace.
4. Document the crate in `README.md` and `docs/ARCHITECTURE.md`.

## Dependencies

Phase 1 has none. Adding one requires a short justification in the pull
request: what it replaces, its size, and its maintenance status.
