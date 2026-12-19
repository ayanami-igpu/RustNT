# Distribution and releases (Phase 7)

## What exists

- `installer/` (`rustnt-installer`): validated, testable **plans** for an
  installation: GPT layout for UEFI or BIOS (`sfdisk` script, `fstab`),
  validated host name, user, locale, time zone and keyboard, and the ordered
  commands (`sfdisk`, `mkfs`, `mount`, `debootstrap`, `chroot` steps, GRUB) as a
  reviewable shell script in which destructive steps are marked. Nothing in
  the crate touches a disk. The user's password is never part of the plan.
- `dist/build-iso.sh` and `dist/live-build/`: Debian live-build configuration
  for a hybrid live ISO (amd64). It needs root and a Debian host.
- The Android installer is the Termux setup in `rustnt-compat`
  (`docs/COMPATIBILITY.md`): scripts for Mode A and Mode B.

## What does not exist yet

- No ISO has been built or booted. `build-iso.sh` is unverified.
- No graphical installer and no executor that runs the plan.
- No desktop in the image: the compositor and UI toolkit are undecided.
- No package repository, no signed releases, no `.deb` packaging of the
  AyanamiOS crates, and `{PACKAGE_EXTENSION}` is still an unresolved
  placeholder.

## Release checklist (for a future 0.1)

1. `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
   `cargo test --workspace`.
2. `cargo run --release -p rustnt-bench -- --compare <baseline>` on the release machine.
3. Build the ISO on a clean Debian host with `dist/build-iso.sh`; boot it in a
   VM (UEFI and BIOS) and run the installer plan against an empty virtual disk.
4. Sign the ISO checksum offline with the maintainers' Ed25519 key; publish the
   key in the keyring format of `rustnt-security`.
5. Tag the release; keep the licenses (`LICENSE`, `LICENSE-AYANAMI`, `NOTICE`)
   in every artifact.
