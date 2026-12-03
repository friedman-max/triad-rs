#!/usr/bin/env bash
# The one command CI and agents run. Exits non-zero on the first failure.
set -euo pipefail
cd "$(dirname "$0")/.."
unset TRIAD_UPDATE # a leaked variable would make the snapshot tests rewrite instead of compare
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Dependency denylist. The pure core and every domain crate must stay free of async runtimes,
# web/IO crates and CLI crates. Domain crates = all workspace members except the per-app
# `*-triad` binaries and `triad-cli` (derived from `cargo metadata`, so new crates are covered).
DOMAIN_CRATES=$(cargo metadata --no-deps --format-version 1 | python3 -c '
import json, sys
members = json.load(sys.stdin)["packages"]
for p in members:
    n = p["name"]
    if n.endswith("-triad") or n == "triad-cli":
        continue
    print(n)
')
[ -n "$DOMAIN_CRATES" ] || { echo "no domain crates found" >&2; exit 1; }
DENY='^(tokio|async-|futures|sqlx|axum|reqwest|hyper|tower|clap|smol|mio|ureq|triad-cli)[a-z0-9_-]* '
for crate in $DOMAIN_CRATES; do
  tree=$(cargo tree -p "$crate" --edges normal --prefix none) # fails the script if the crate is unknown
  if echo "$tree" | grep -E "$DENY"; then
    echo "$crate must not depend on async runtimes, web/IO crates, CLI crates or triad-cli" >&2
    exit 1
  fi
done
echo "ALL CHECKS PASSED"
