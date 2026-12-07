#!/usr/bin/env bash
# Browser tests: builds the server, starts it on a free port with a fresh seed, runs every
# *.test.js under Playwright (Chromium) with axe, and stops the server.
#
#   demo/pawtrace/pawtrace-web/e2e/run.sh            # all
#   demo/pawtrace/pawtrace-web/e2e/run.sh shop.test.js
#
# Needs Node 22 and Playwright with Chromium (`npm i -g playwright && npx playwright install
# chromium` if `node -e "require('playwright')"` fails). axe-core comes from `npm ci` here.
# A Playwright installed elsewhere is found through NODE_PATH (its node_modules directory).
# Videos and screenshots go to $PAWTRACE_ARTIFACTS (default: <tmp>/pawtrace-artifacts).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../../.." && pwd)"
cd "$root"
cargo build -q -p pawtrace-web
[ -d "$here/node_modules/axe-core" ] || (cd "$here" && npm ci --no-audit --no-fund)
port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
log="$(mktemp)"
PORT="$port" RUST_LOG=warn PAWTRACE_PAYMENT_DELAY_MS=4000 PAWTRACE_PAYMENT_TIMEOUT_MS=9000 PAWTRACE_PAYMENT_DECLINE_BPS=0 "${CARGO_TARGET_DIR:-$root/target}/debug/pawtrace-web" >"$log" 2>&1 &
server=$!
trap 'kill $server 2>/dev/null || true; rm -f "$log"' EXIT
for _ in $(seq 1 100); do
  curl -sf -o /dev/null "http://127.0.0.1:$port/" && break
  kill -0 $server 2>/dev/null || { cat "$log"; exit 1; }
  sleep 0.1
done
cd "$here"
if [ $# -eq 0 ]; then set -- *.test.js; fi
PAWTRACE_URL="http://127.0.0.1:$port" node --test --test-concurrency=1 "$@"
