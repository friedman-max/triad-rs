#!/usr/bin/env bash
# Runs the benchmark contract (see README.md) against every implementation that is built.
#
# Usage: bench/run.sh [impl ...]        impls: triad-rs go fastify express fastapi
#
# Environment:
#   DATABASE_URL   Postgres to use (default postgres://bench:bench@localhost:5432/bench).
#   SERVER_CPUS    taskset list for the server (default 0-1).
#   LOAD_CPUS      taskset list for oha (default 2-3).
#   DURATION       measured run per cell (default 10s); WARMUP before it (default 3s).
#   CONCURRENCY    space-separated levels (default "16 64 256").
#   OHA            oha binary (default: oha on PATH).
#   TRIAD_BIN      triad-rs server binary (default: build bench/triad-rs).
#   GO_BIN         Go server binary (default: build bench/go into $OUT/bench-go).
#   PYTHON         Python with requirements.txt installed (default python3).
#   OUT            results directory (default bench/results/<UTC timestamp>).
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
export DATABASE_URL="${DATABASE_URL:-postgres://bench:bench@localhost:5432/bench}"
SERVER_CPUS="${SERVER_CPUS:-0-1}"
LOAD_CPUS="${LOAD_CPUS:-2-3}"
DURATION="${DURATION:-10s}"
WARMUP="${WARMUP:-3s}"
CONCURRENCY="${CONCURRENCY:-16 64 256}"
OHA="${OHA:-oha}"
PYTHON="${PYTHON:-python3}"
OUT="${OUT:-$HERE/results/$(date -u +%Y%m%dT%H%M%SZ)}"
PORT=18080
BASE="http://127.0.0.1:$PORT"
IMPLS=("$@")
[ ${#IMPLS[@]} -eq 0 ] && IMPLS=(triad-rs go fastify express fastapi)

mkdir -p "$OUT"
command -v "$OHA" >/dev/null || { echo "oha not found (cargo install oha)" >&2; exit 1; }
command -v jq >/dev/null || { echo "jq not found" >&2; exit 1; }

reset_db() {
  psql "$DATABASE_URL" -q -v ON_ERROR_STOP=1 <<'SQL'
DROP TABLE IF EXISTS bench_tasks;
DO $$ DECLARE t text; BEGIN
  FOR t IN SELECT tablename FROM pg_tables WHERE schemaname = 'public' AND tablename LIKE 'triad_%' LOOP
    EXECUTE format('DROP TABLE IF EXISTS %I CASCADE', t);
  END LOOP;
END $$;
SQL
  psql "$DATABASE_URL" -q -v ON_ERROR_STOP=1 -f "$HERE/schema.sql"
}

start() {
  local impl=$1
  case $impl in
    triad-rs)
      local bin="${TRIAD_BIN:-$HERE/triad-rs/target/release/bench-triad-rs}"
      [ -x "$bin" ] || (cd "$HERE/triad-rs" && cargo build --release --quiet)
      PORT=$PORT taskset -c "$SERVER_CPUS" "$bin" ;;
    go)
      local bin="${GO_BIN:-$OUT/bench-go}"
      [ -x "$bin" ] || (cd "$HERE/go" && go build -o "$bin" .)
      PORT=$PORT taskset -c "$SERVER_CPUS" "$bin" ;;
    fastify|express)
      PORT=$PORT taskset -c "$SERVER_CPUS" node "$HERE/node/$impl.js" ;;
    fastapi)
      (cd "$HERE/python" && PORT=$PORT taskset -c "$SERVER_CPUS" "$PYTHON" -m uvicorn app:app \
        --host 127.0.0.1 --port "$PORT" --workers "${WORKERS:-2}" --no-access-log --log-level warning) ;;
    *) echo "unknown impl: $impl" >&2; return 1 ;;
  esac
}

# Total CPU seconds (user+sys) and RSS in KiB for a process tree rooted at $1.
tree_pids() { local p=$1; echo "$p"; for c in $(pgrep -P "$p" || true); do tree_pids "$c"; done; }
cpu_ticks() { local s=0; for p in $(tree_pids "$1"); do [ -r /proc/$p/stat ] && s=$((s + $(awk '{print $14+$15}' /proc/$p/stat))); done; echo $s; }
rss_kib() { local s=0; for p in $(tree_pids "$1"); do [ -r /proc/$p/status ] && s=$((s + $(awk '/VmRSS/{print $2}' /proc/$p/status))); done; echo $s; }
HZ=$(getconf CLK_TCK)

load() { # load <name> <conc> <oha args...>
  local name=$1 c=$2; shift 2
  taskset -c "$LOAD_CPUS" "$OHA" --no-tui -z "$WARMUP" -c "$c" "$@" >/dev/null 2>&1 || true
  local t0; t0=$(cpu_ticks "$SPID")
  taskset -c "$LOAD_CPUS" "$OHA" --no-tui --output-format json -z "$DURATION" -c "$c" "$@" > "$OUT/$IMPL-$name-c$c.json"
  local t1; t1=$(cpu_ticks "$SPID")
  local secs=${DURATION%s}
  local cpu; cpu=$(awk -v a="$t0" -v b="$t1" -v hz="$HZ" -v s="$secs" 'BEGIN{printf "%.0f", (b-a)/hz/s*100}')
  local rss; rss=$(rss_kib "$SPID")
  jq -r --arg impl "$IMPL" --arg name "$name" --arg c "$c" --arg cpu "$cpu" --arg rss "$((rss / 1024))" '
    [ $impl, $name, $c,
      (.summary.requestsPerSec | floor),
      ((.latencyPercentiles.p50 // 0) * 1000 | . * 100 | round / 100),
      ((.latencyPercentiles.p95 // 0) * 1000 | . * 100 | round / 100),
      ((.latencyPercentiles.p99 // 0) * 1000 | . * 100 | round / 100),
      ((.statusCodeDistribution | to_entries | map("\(.key):\(.value)") | join(" "))),
      $cpu, $rss ] | @tsv' "$OUT/$IMPL-$name-c$c.json" | tee -a "$OUT/results.tsv"
}

{
  echo "# $(date -u +%FT%TZ) $(uname -srm), $(nproc) CPUs; server on $SERVER_CPUS, oha on $LOAD_CPUS; $DURATION per cell after $WARMUP warm-up"
  printf 'impl\tendpoint\tconc\treq_s\tp50_ms\tp95_ms\tp99_ms\tstatus\tserver_cpu_pct\tserver_rss_mib\n'
} > "$OUT/results.tsv"

for IMPL in "${IMPLS[@]}"; do
  reset_db
  start "$IMPL" > "$OUT/$IMPL.log" 2>&1 &
  SPID=$!
  for _ in $(seq 100); do curl -fs "$BASE/health" >/dev/null 2>&1 && break; sleep 0.1; done
  curl -fs "$BASE/health" >/dev/null || { echo "$IMPL did not start; see $OUT/$IMPL.log" >&2; kill "$SPID" 2>/dev/null; continue; }
  curl -fs -X POST -H 'content-type: application/json' -d '{"Create":{"title":"Buy milk"}}' \
    "$BASE/tasks/seed-1/commands" >/dev/null
  for c in $CONCURRENCY; do
    load health "$c" "$BASE/health"
    load read "$c" "$BASE/tasks/seed-1"
    load create "$c" --rand-regex-url -m POST -T application/json -d '{"Create":{"title":"Buy milk"}}' \
      "$BASE/tasks/[a-z0-9]{20}/commands"
  done
  for p in $(tree_pids "$SPID" | sort -rn); do kill "$p" 2>/dev/null || true; done
  wait "$SPID" 2>/dev/null || true
  sleep 1
done

echo "results: $OUT/results.tsv"
