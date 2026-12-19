#!/bin/sh
# Builds the AyanamiOS live ISO with Debian live-build.
#
# Requirements: a Debian-based host, root, the `live-build` package, several
# GiB of free disk space and network access to a Debian mirror.
# This script has not been run in the project's CI; review it before use.
set -eu

here="$(cd "$(dirname "$0")" && pwd)"
work="${1:-$here/build}"

if [ "$(id -u)" -ne 0 ]; then
    echo "error: building the ISO needs root (live-build uses chroots and mounts)" >&2
    exit 1
fi
if ! command -v lb >/dev/null 2>&1; then
    echo "error: live-build is not installed (apt-get install live-build)" >&2
    exit 1
fi

mkdir -p "$work"
cp -r "$here/live-build/." "$work/"
cd "$work"
chmod +x auto/config
lb clean --purge
lb config
lb build
echo "ISO written to: $(ls -1 "$work"/*.iso 2>/dev/null | head -n 1)"
