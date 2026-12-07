#!/usr/bin/env bash
# Runs bench.mjs against a release build of bank-web with the state cache on and off, over the
# in-memory store and, when BENCH_DATABASE_URL is set, over Postgres too.
#
#   examples/bank-web/e2e/bench.sh [rounds] [tabs,tabs,...]
#   BENCH_DATABASE_URL=postgres://... examples/bank-web/e2e/bench.sh
#
# Use a database (or a schema, `?options=-csearch_path%3Dname`) you can throw away: bank-web
# migrates it and writes accounts named bench-*.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
export BANK_WEB_RELEASE=1
for cache in 10000 0; do
  TRIAD_STATE_CACHE=$cache DATABASE_URL='' "$here/run.sh" bench.mjs "$@" | grep -v '^artifacts:'
  if [ -n "${BENCH_DATABASE_URL:-}" ]; then
    TRIAD_STATE_CACHE=$cache DATABASE_URL="$BENCH_DATABASE_URL" "$here/run.sh" bench.mjs "$@" | grep -v '^artifacts:'
  fi
done
