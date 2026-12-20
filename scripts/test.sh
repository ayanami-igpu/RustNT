#!/bin/sh
# Runs the workspace tests. Builds go to $HOME so this also works on Android,
# where shared storage (/storage/emulated/0) cannot execute binaries.
set -eu
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cache/rustnt-target}"
exec cargo test --workspace --no-fail-fast "$@"
