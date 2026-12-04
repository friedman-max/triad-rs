# HTTP + Postgres benchmark

> **One run on one machine (2026-12-04).** Read it as the order of magnitude, not as a precise score: the caveats are below. The servers, the load script and the raw results are not kept in this repository. They are at commit [`b476db5`](https://github.com/justhamade/triad-rs/tree/b476db55ed4c13eb53d795744cb3494350bc7cb6/bench/), and the links on this page point there.

The question: what does triad-rs cost per request compared with a hand-written service in other common stacks, for the same small contract over the same Postgres?

## The contract

Every implementation serves the same three endpoints on `127.0.0.1:$PORT` and reads `DATABASE_URL`.

| Endpoint | Behaviour |
|---|---|
| `GET /health` | `200 {"status":"ok"}`. No database. Measures the framework and the HTTP stack. |
| `POST /tasks/{id}/commands` with `{"Create":{"title":"..."}}` | Creates task `id`. `200` with the task; `409 task.already_exists` if `id` exists; `422 task.invalid_title` unless the trimmed title is 1 to 200 characters. Errors are `application/problem+json`. |
| `GET /tasks/{id}` | `200` with the task, `404` if there is none. |

Each server uses a pool of at most 10 Postgres connections in total (the Node and Python servers split it across their workers).

| Directory | Stack | What a create does |
|---|---|---|
| [`triad-rs/`](https://github.com/justhamade/triad-rs/blob/b476db55ed4c13eb53d795744cb3494350bc7cb6/bench/triad-rs/src/main.rs) | triad-rs 0.2.0: the `tasks` example, `Persistence::StateStored`, `triad_http::Api`, `PostgresStore`, axum 0.8, tokio | Load the state row, `decide`, check the result against the declaration, then one transaction: the state row, the global log row and the outbox row, under the global log lock (`LOG_LOCK`) |
| [`go/`](https://github.com/justhamade/triad-rs/blob/b476db55ed4c13eb53d795744cb3494350bc7cb6/bench/go/main.go) | Go 1.24 `net/http` (method patterns), pgx v5 pool | One `INSERT ... ON CONFLICT DO NOTHING` |
| [`node/fastify.js`](https://github.com/justhamade/triad-rs/blob/b476db55ed4c13eb53d795744cb3494350bc7cb6/bench/node/fastify.js) | Node 22, Fastify 5, `pg`, 2 cluster workers | One `INSERT ... ON CONFLICT DO NOTHING` |
| [`node/express.js`](https://github.com/justhamade/triad-rs/blob/b476db55ed4c13eb53d795744cb3494350bc7cb6/bench/node/express.js) | Node 22, Express 5, `pg`, 2 cluster workers | One `INSERT ... ON CONFLICT DO NOTHING` |
| [`python/app.py`](https://github.com/justhamade/triad-rs/blob/b476db55ed4c13eb53d795744cb3494350bc7cb6/bench/python/app.py) | Python 3.13, FastAPI, uvicorn (uvloop, httptools), asyncpg, 2 workers | One `INSERT ... ON CONFLICT DO NOTHING` |

The others use [`schema.sql`](https://github.com/justhamade/triad-rs/blob/b476db55ed4c13eb53d795744cb3494350bc7cb6/bench/schema.sql). triad-rs uses its own tables (`PostgresStore::migrate`).

**This is not like for like on writes.** A triad-rs create writes three rows, keeps a global log and an outbox, and serializes the commit under a lock. The others write one row. That gap is the point of the measurement (what the extra guarantees cost), but read the create column as "triad-rs with its guarantees" against "one INSERT", not as framework against framework.

Not measured: TriadJS, NestJS, Hono, PHP/Laravel, Java (Spring), .NET, and an nginx static baseline. To add one, restore the benchmark from that commit, add a directory that follows the contract and a `case` in `run.sh`.

## Reproduce

Check out the benchmark from commit `b476db5` first (`git checkout b476db5 -- bench`). You need Postgres 16 (any recent version should work), [oha](https://github.com/hatoo/oha) (`cargo install oha`), `jq`, `taskset` (util-linux), and the toolchain for each stack you want to run.

```sh
createuser bench --pwprompt            # password: bench
createdb bench --owner bench
(cd bench/triad-rs && cargo build --release)
(cd bench/node && npm ci)
python3 -m venv /tmp/benchvenv && /tmp/benchvenv/bin/pip install -r bench/python/requirements.txt
PYTHON=/tmp/benchvenv/bin/python bench/run.sh                # all five
bench/run.sh triad-rs go                                     # or some of them
```

`run.sh` drops and recreates the tables before each implementation, starts the server pinned to `SERVER_CPUS` (default `0-1`), seeds `seed-1`, then for each concurrency level (`CONCURRENCY`, default `16 64 256`) runs oha pinned to `LOAD_CPUS` (default `2-3`) against `/health`, `GET /tasks/seed-1` and creates with random 20-character ids, each for a `WARMUP` (3s, discarded) and then a `DURATION` (10s, measured). It writes the raw oha JSON per cell and a `results.tsv` with requests per second, p50/p95/p99 latency, the status-code counts, the server's CPU use (user + system time of the whole process tree over the run, so 200% is both cores) and its resident memory at the end of the run.

`bench/triad-rs` is its own Cargo workspace with path dependencies on this repository's crates, so it builds the code on your branch.

## Caveats

- **One shared machine.** The results below come from a single 4-vCPU cloud VM. Postgres is not pinned and competes with the server for cores 0-1 and with oha for cores 2-3. Absolute numbers will differ on real hardware; compare rows, not machines.
- **Postgres is local and untuned**, with `fsync` and `synchronous_commit` on (the defaults). Write throughput depends heavily on the disk's fsync latency.
- **Node and Python run 2 workers** to use both server cores; Go and tokio use both cores in one process.
- **Short runs** (10s per cell, one run each). Expect a few percent of noise; treat differences under about 10% as equal.
- The load generator runs on the same box, so at high request rates it is part of what is measured.
- **Reads are not cached** by any implementation. triad-rs's state cache (`Runtime::with_state_cache`) is off in this server.

## Results

Run on 2026-12-04 at commit `b832978`, with `bench/run.sh` defaults: a 4-vCPU Intel Xeon @ 2.10GHz VM with 15 GiB RAM, Linux 6.18, Postgres 16.15, Rust 1.97.0 release build (thin LTO), Go 1.24.7, Node 22.23, Python 3.13.18, oha 1.17.0. Every request in every cell returned 200. Raw oha JSON and `results.tsv`: [`results/2026-12-04-draft/`](https://github.com/justhamade/triad-rs/tree/b476db55ed4c13eb53d795744cb3494350bc7cb6/bench/results/2026-12-04-draft).

**Requests per second** at 16 / 64 / 256 concurrent connections:

| | `GET /health` | `GET /tasks/{id}` | `POST` create |
|---|---|---|---|
| triad-rs | 149.6k / 186.3k / 218.5k | 23.4k / 18.2k / 19.2k | 2.43k / 2.19k / 2.43k |
| triad-rs without `LOG_LOCK` (see below; unsafe) | 159.4k / 198.4k / 211.8k | 21.7k / 19.9k / 18.9k | 5.37k / 4.70k / 5.08k |
| Go net/http + pgx | 81.7k / 96.8k / 106.2k | 31.9k / 32.6k / 31.3k | 12.6k / 12.5k / 12.4k |
| Fastify (2 workers) | 92.8k / 92.6k / 107.9k | 20.2k / 21.2k / 18.5k | 10.4k / 10.1k / 10.3k |
| Express (2 workers) | 16.6k / 19.9k / 18.4k | 8.9k / 8.7k / 9.5k | 8.0k / 6.6k / 7.6k |
| FastAPI (2 workers) | 19.0k / 19.7k / 20.5k | 6.4k / 7.2k / 7.6k | 6.5k / 7.1k / 6.6k |

**p99 latency (ms) at 64 connections, server CPU and memory:**

| | health p99 | read p99 | create p99 | server CPU during creates | RSS after the run |
|---|---|---|---|---|---|
| triad-rs | 2.25 | 6.45 | 48.1 | 66% | 23 MiB |
| triad-rs without `LOG_LOCK` | 2.31 | 6.17 | 21.4 | 89% | 22 MiB |
| Go | 3.07 | 4.98 | 9.2 | 88% | 29 MiB |
| Fastify | 1.73 | 5.22 | 12.8 | 92% | 242 MiB (3 processes) |
| Express | 11.01 | 20.36 | 41.7 | 142% | 325 MiB (3 processes) |
| FastAPI | 6.93 | 20.25 | 23.8 | 189% | 154 MiB (3 processes) |

CPU is the server process tree's share of the two server cores (200% is both cores busy); Postgres is not included.

### What the numbers say

- **`/health` measures axum and hyper, not triad-rs.** The route is a plain axum handler that never touches the runtime. It shows the HTTP stack under triad-rs's `Api` is not the bottleneck.
- **Reads are in the same range as Fastify and about 30-40% below Go.** A read is one `SELECT version, state FROM triad_states`, then the JSONB state is decoded into the aggregate and encoded again for the response. The server is not CPU-bound (114-144%), and throughput falls from 16 to 64 connections, which points at waiting in the sqlx pool rather than at triad-rs code. Not investigated further.
- **Creates are the finding: triad-rs writes top out at about 2,400 per second, 5x below Go, with the server at 66% CPU.** During a 64-connection create run, 7 to 9 of the 10 database connections were waiting on `Lock:advisory` (sampled from `pg_stat_activity`). That is `LOG_LOCK`, the global advisory lock added to fix issue #6 (`read_all` skipping events that commit out of order). It is held from the log insert until the commit returns, so it is held through the WAL flush: commits are serialized, and Postgres cannot group them. Write throughput is capped at roughly one commit per fsync, whatever the hardware's parallelism.
- **Without the lock, triad-rs doubles to about 5,000 creates per second.** That build exists only to measure the lock's cost; it is **not safe** (it brings back issue #6) and is not in the repository. To reproduce it, change `WITH lock AS (SELECT pg_advisory_xact_lock($12))` to `WITH lock AS (SELECT $12::bigint AS l)` in `crates/triad-store-postgres/src/lib.rs`, build `bench/triad-rs` into a separate `CARGO_TARGET_DIR`, and run with `TRIAD_BIN=<that binary> bench/run.sh triad-rs`. The remaining gap to Go is the extra work per create: three rows instead of one, and more round trips (load, state row, log and outbox, commit).

### Options for the write ceiling (not implemented; for review)

1. **Order the log by transaction id instead of taking a lock.** Store `pg_current_xact_id()` on each `triad_log` row, and have `read_all` return only rows from transactions older than `pg_snapshot_xmin(pg_current_snapshot())`, ordered by `(xid, position)`. Commits run in parallel again. Cost: the cursor becomes a pair, which changes `read_all`, checkpoints and `LogRecord`.
2. **Tolerate gaps with a high-water mark (Marten's approach).** Keep the `u64` position. A reader stops at the first missing position and only skips it once it is older than a timeout (a rolled-back transaction). Cost: projections lag by up to the timeout when a write rolls back.
3. **Keep the lock and document the ceiling.** It is correct and simple, and 2,000+ writes per second is enough for many services. Cost: the ceiling is set by disk fsync latency.
