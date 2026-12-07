#!/usr/bin/env bash
# Browser tests for bank-web: builds the server (unless BANK_WEB_BIN names one), starts it on a
# free port, runs every *.test.js under Playwright (headless Chromium), and stops the server.
#
#   examples/bank-web/e2e/run.sh                   # all tests
#   examples/bank-web/e2e/run.sh smoke.test.js     # one file
#   examples/bank-web/e2e/run.sh bench.mjs         # a script: run with node, not node --test
#
# `cargo test -p bank-web --test browser -- --ignored` runs this with the binary cargo built.
# Needs Node 20+. Playwright 1.65.2 comes from `npm ci` here (or NODE_PATH); Chromium from
# `npx playwright install chromium` (once per machine). The server inherits the environment, so
# DATABASE_URL and TRIAD_STATE_CACHE apply. BANK_WEB_RELEASE=1 builds with --release.
# Videos and traces go to $BANK_WEB_ARTIFACTS (default: <tmp>/bank-web-artifacts).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
cd "$here"
if ! node -e "require('playwright')" 2>/dev/null; then
  npm ci --no-audit --no-fund
fi
bin="${BANK_WEB_BIN:-}"
if [ -z "$bin" ]; then
  profile=debug
  flags=()
  if [ "${BANK_WEB_RELEASE:-}" = 1 ]; then profile=release; flags=(--release); fi
  (cd "$root" && cargo build -q --locked -p bank-web ${flags[@]+"${flags[@]}"})
  bin="${CARGO_TARGET_DIR:-$root/target}/$profile/bank-web"
fi
port=$(node -e 'const s=require("net").createServer().listen(0,"127.0.0.1",()=>{console.log(s.address().port);s.close()})')
log="$(mktemp)"
PORT="$port" RUST_LOG="${RUST_LOG:-warn}" "$bin" >"$log" 2>&1 &
server=$!
trap 'kill $server 2>/dev/null || true; wait $server 2>/dev/null || true; rm -f "$log"' EXIT
for _ in $(seq 1 100); do
  curl -sf -o /dev/null "http://127.0.0.1:$port/" && break
  kill -0 $server 2>/dev/null || { cat "$log"; exit 1; }
  sleep 0.1
done
if ! curl -sf -o /dev/null "http://127.0.0.1:$port/"; then
  echo "bank-web did not become ready within 10 seconds" >&2
  cat "$log" >&2
  exit 1
fi
export BANK_WEB_URL="http://127.0.0.1:$port"
if [ $# -eq 0 ]; then set -- *.test.js; fi
status=0
case "$1" in
  *.mjs) node "$@" || status=$? ;;
  *) node --test --test-concurrency=1 "$@" || status=$? ;;
esac
if [ $status -ne 0 ]; then
  echo "--- server log ---" >&2
  cat "$log" >&2
fi
echo "artifacts: ${BANK_WEB_ARTIFACTS:-${TMPDIR:-/tmp}/bank-web-artifacts}"
exit $status
