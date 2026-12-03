#!/usr/bin/env bash
# The one command CI and agents run. Exits non-zero on the first failure.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
# Dependency denylist: the pure core and every domain crate must stay free of async runtimes,
# web/IO crates and CLI crates. Add new domain crates to DOMAIN_CRATES.
DOMAIN_CRATES="triad-core bank ledger"
DENY='^(tokio|async-std|futures|sqlx|axum|reqwest|hyper|tower|clap) '
for crate in $DOMAIN_CRATES; do
  if cargo tree -p "$crate" --edges normal --prefix none | grep -E "$DENY"; then
    echo "$crate must not depend on async runtimes, web/IO or CLI crates" >&2
    exit 1
  fi
done
echo "ALL CHECKS PASSED"
