#!/usr/bin/env bash
# The one command CI and agents run. Exits non-zero on the first failure.
# clippy, test and the denylist pass --locked so they build Cargo.lock and not
# a newer graph. The supply-chain policy is a separate command: `cargo deny --locked check`.
set -euo pipefail
cd "$(dirname "$0")/.."
unset TRIAD_UPDATE # a leaked variable would make the snapshot tests rewrite instead of compare
python3 scripts/check_migrations.py
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked

# Dependency denylist. The pure core and every domain crate must stay free of async runtimes,
# web/IO crates and CLI crates. Domain crates = all workspace members EXCEPT the per-app `*-triad`
# binaries, `triad-cli`, and crates that opt out with `[package.metadata.triad] role = "adapter"`
# (runtime, stores, HTTP, servers). Fail-closed: a new crate is treated as domain until marked.
DOMAIN_CRATES=$(cargo metadata --no-deps --format-version 1 --locked | python3 -c '
import json, sys
members = json.load(sys.stdin)["packages"]
for p in members:
    n = p["name"]
    role = ((p.get("metadata") or {}).get("triad") or {}).get("role")
    if n.endswith("-triad") or n in ("triad-cli", "triad-rs-cli", "cargo-triad") or role == "adapter":
        continue
    print(n)
')
[ -n "$DOMAIN_CRATES" ] || { echo "no domain crates found" >&2; exit 1; }
DENY='^(tokio|async-|futures|sqlx|axum|reqwest|hyper|tower|clap|smol|mio|ureq|triad-cli)[a-z0-9_-]* '
for crate in $DOMAIN_CRATES; do
  tree=$(cargo tree -p "$crate" --locked --edges normal --prefix none) # fails the script if the crate is unknown
  if echo "$tree" | grep -E "$DENY"; then
    echo "$crate must not depend on async runtimes, web/IO crates, CLI crates or triad-cli" >&2
    exit 1
  fi
done
echo "ALL CHECKS PASSED"
