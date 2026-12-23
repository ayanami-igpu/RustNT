#!/bin/sh
# Builds the AyanamiOS live ISO with Debian live-build.
#
# Requirements: a Debian-based host, root, the `live-build` and `rustc`/
# `cargo` packages, several GiB of free disk space and network access to a
# Debian mirror. The build copies the repository into the chroot so the
# 0100-install-rustnt hook can compile and install the userspace.
#
# Usage: dist/build-iso.sh [WORKDIR]
# This script has not been run in the project's CI; review it before use.
set -eu

here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/.." && pwd)"
work="${1:-$here/build}"

if [ "$(id -u)" -ne 0 ]; then
    echo "error: building the ISO needs root (live-build uses chroots and mounts)" >&2
    exit 1
fi
if ! command -v lb >/dev/null 2>&1; then
    echo "error: live-build is not installed (apt-get install live-build)" >&2
    exit 1
fi

mkdir -p "$work/config/chroot-contents/ayanami-rustnt"
# Copy the workspace into the chroot contents; the hook builds it in
# release mode inside the chroot. Exclude build artifacts.
tar -C "$repo" \
    --exclude='./target' \
    --exclude='./dist/build' \
    --exclude='./.git' \
    -cf - . | tar -C "$work/config/chroot-contents/ayanami-rustnt" -xf -

cd "$work"
chmod +x auto/config config/hooks/live/*.hook.chroot
lb clean --purge
lb config
lb build
iso="$(ls -1 "$work"/*.iso 2>/dev/null | head -n 1)"
echo "ISO written to: $iso"
if [ -n "${iso:-}" ] && command -v isoinfo >/dev/null 2>&1; then
    echo "Volume id: $(isoinfo -d -i "$iso" 2>/dev/null | sed -n 's/^Volume id: //p')"
fi
