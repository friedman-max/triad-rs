#!/usr/bin/env bash
# End-to-end smoke test: bank-server (in-memory or $DATABASE_URL) + Ministack S3/SQS.
# setup.sh applies examples/aws-deploy/envs/local, which creates the queue and bucket.
# Starts bank-server on $PORT (default 18080), sends commands, then checks that the outbox
# relay delivered the events to SQS and that an export landed in S3. Exits non-zero on failure.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
# shellcheck source=examples/local-ministack/env.sh
. "$here/env.sh"
"$here/setup.sh" >/dev/null
TRIAD_EVENTS_QUEUE_URL="$(awsl sqs get-queue-url --queue-name "$TRIAD_EVENTS_QUEUE_NAME" --query QueueUrl --output text)"
export TRIAD_EVENTS_QUEUE_URL
# Start from an empty queue (local Ministack only; env.sh refuses non-local endpoints), so old
# messages from earlier runs do not hide this run's.
awsl sqs purge-queue --queue-url "$TRIAD_EVENTS_QUEUE_URL"
export PORT="${PORT:-18080}"
base="http://127.0.0.1:$PORT"
id="smoke-$(date +%s)"

(cd "$root" && cargo build -q -p bank-server)
"$root/target/debug/bank-server" > "${TMPDIR:-/tmp}/bank-server-smoke.log" 2>&1 &
server=$!
trap 'kill $server 2>/dev/null || true' EXIT
for _ in $(seq 1 50); do curl -fsS "$base/healthz" >/dev/null 2>&1 && break; sleep 0.2; done

fail() { echo "FAIL: $*" >&2; echo "--- server log ---" >&2; cat "${TMPDIR:-/tmp}/bank-server-smoke.log" >&2; exit 1; }
post() { curl -sS -o /dev/stderr -w '%{http_code}' -X POST "$base$1" -H 'content-type: application/json' -d "$2"; }

[ "$(post "/accounts/$id/commands" '{"Open":{"owner":"ada","overdraft_limit_cents":0}}' 2>/dev/null)" = 200 ] || fail "Open"
[ "$(post "/accounts/$id/commands" '{"Deposit":{"amount_cents":500}}' 2>/dev/null)" = 200 ] || fail "Deposit"
[ "$(post "/accounts/$id/commands" '{"Withdraw":{"amount_cents":9999}}' 2>/dev/null)" = 422 ] || fail "overdraw should be 422"
echo "ok: commands (Open, Deposit, rejected Withdraw)"

found=""
for _ in $(seq 1 30); do
  msgs="$(awsl sqs receive-message --queue-url "$TRIAD_EVENTS_QUEUE_URL" --max-number-of-messages 10 --wait-time-seconds 1 --query 'Messages[].Body' --output text || true)"
  case "$msgs" in *"$id"*) found="$(printf '%s\n' "$msgs" | tr '\t' '\n' | grep -m1 "$id")"; break ;; esac
done
[ -n "$found" ] || fail "no outbox message for $id reached SQS"
echo "ok: outbox relay delivered events to SQS, e.g. $found"

[ "$(post "/accounts/$id/export" '' 2>/dev/null)" = 200 ] || fail "export"
awsl s3 cp "s3://$TRIAD_EXPORT_BUCKET/exports/Account/$id.json" - | grep -q '"Deposited"' || fail "export object"
echo "ok: export written to s3://$TRIAD_EXPORT_BUCKET/exports/Account/$id.json"
echo "SMOKE PASSED"
