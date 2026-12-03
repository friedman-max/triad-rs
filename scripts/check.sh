#!/usr/bin/env bash
# The one command CI and agents run. Exits non-zero on the first failure.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
# Dependency denylist: the pure core must stay free of async runtimes and I/O crates.
if cargo tree -p triad-core --edges normal --prefix none | grep -E '^(tokio|async-std|futures|sqlx|reqwest|hyper|clap) '; then
  echo "triad-core must not depend on async runtimes or I/O crates" >&2
  exit 1
fi
echo "ALL CHECKS PASSED"
