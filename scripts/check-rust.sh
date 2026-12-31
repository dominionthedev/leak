#!/usr/bin/env bash
# The Rust counterpart of check.sh, used by both `make check-rust` and CI.
set -euo pipefail
cd "$(dirname "$0")/../rust"

echo "==> fmt"
cargo fmt --check

echo "==> clippy"
cargo clippy --all-targets -- -D warnings

echo "==> test"
cargo test

echo "==> doc"
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps

echo "all checks passed"
