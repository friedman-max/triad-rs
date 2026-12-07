#!/usr/bin/env bash
# Run from a checkout with tags fetched. Use a disposable Postgres database:
# this runs the release's unmodified tests, which may create/drop test schemas.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

release=$(git tag --list 'v*' --sort=-version:refname | sed -n '1p')
if [[ -z "$release" ]]; then
    echo "SKIP previous-release Postgres compatibility: no v* release tags exist."
    exit 0
fi
: "${TRIAD_TEST_DATABASE_URL:?set TRIAD_TEST_DATABASE_URL to a disposable Postgres database}"
# Keep the target outside the temporary checkout and resolve relative paths now.
CARGO_TARGET_DIR="$(realpath -m "${CARGO_TARGET_DIR:-target}")"
export CARGO_TARGET_DIR
previous=$(mktemp -d)
trap 'rm -rf "$previous"' EXIT
git archive "$release" | tar -x -C "$previous"

echo "Applying current migrations before testing release $release"
cargo test --locked -p triad-rs-store-postgres --test previous_release -- --ignored --exact migrate_for_previous_release
echo "Running unchanged Postgres tests from $release against the current schema"
(
    cd "$previous"
    cargo test --locked -p triad-rs-store-postgres
)
