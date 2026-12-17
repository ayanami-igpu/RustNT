#!/usr/bin/env sh
# Runs the same checks as CI. Usage: scripts/check.sh
set -eu

cd "$(dirname "$0")/.."

cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
