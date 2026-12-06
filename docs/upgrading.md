# Upgrading from 0.1.0 to 0.2.0

0.2.0 is a breaking release and **it is not published**. crates.io still serves 0.1.0. A `cargo-triad` built from this repository pins new projects at `=0.2.0`, which `crates.io` cannot resolve until someone publishes. Until then, `cargo triad new --version 0.1.0` keeps the published crates, and `--git` or `--path-to-triad` uses this tree.

`ExecError` and `StoreError` are exhaustive enums. A `match` that listed every variant in 0.1.0 does not compile against 0.2.0 until it handles the new ones. `EventDecl` and `ExecuteOptions` grew fields, so a struct literal that named every field does not compile; the constructors (`EventDecl::new`, `ExecuteOptions::at_version`, `retrying`, `idempotent`) do.

## Rust API

| Change | What to do |
|---|---|
| `ExecError::Panicked(String)`, code `triad.internal` | A panic in `decide` or `evolve` is this error and saves nothing. HTTP responses use a generic detail; the message stays on the error for your log. Add a match arm. |
| `ExecError::IdempotencyMismatch`, code `triad.idempotency_mismatch` | The same idempotency key was sent with a different command. HTTP 409, `Retry-After: 0`. Add a match arm. |
| `StoreError::IdempotencyMismatch` | Same condition, one layer down. `From<StoreError> for ExecError` maps it. |
| `EventDecl.upcasters` | Struct literals need the field. `EventDecl::new` sets it to an empty vec. Register steps with `upcast_from` or `upcast_renamed_from` when you bump `version`. |
| `ExecuteOptions.idempotency_key` | Struct literals need the field (`None` keeps the old behaviour). Prefer `ExecuteOptions::idempotent(key)`. |
| `Policy::react` | The second argument is `&PolicyContext` (metadata, stream id, event id, position), not `&EventMeta`. `Policy` was not in the published 0.1.0 crates; this breaks code written against main after 0.1.0. |
| `PostgresStore::connect` acquire timeout | The default is 2 seconds (`PoolConfig::acquire_timeout`). sqlx's default was 30 seconds. A saturated pool now fails fast, which is what `/readyz` needs. Pass `connect_with` or `connect_configured` to choose another budget. |
| `Store` methods for checkpoints, idempotency and timers | They have default implementations that return a store error. `MemoryStore` and `PostgresStore` implement them. A hand-written store compiles and fails only when something calls the new methods. |
| `Store::load_enriched_after` | Used by the state cache. The default filters `load_enriched`, so a hand-written store compiles unchanged; override it to read only the new rows. |
| `new_event_id()` returns a UUIDv7 | Event ids were `<nanos hex>-<counter hex>`, unique only within one process. They are now hyphenated UUIDv7 strings, unique everywhere. Code that parsed the old format must stop; treat the id as opaque. |
| `triad-core` has a default `derive` feature | It brings in `triad-rs-macros` for `#[derive(Variants, DomainError)]`. `default-features = false` drops it. |
| `LogRecord.recorded_at_ms` | Struct literals that named every field need this one. It is when the store recorded the event, in milliseconds since the Unix epoch. `0` means the record was rebuilt from a set-aside row, which does not keep the original time. |

`Ctx` is `#[non_exhaustive]`. The actor, tenant, correlation and causation fields added after 0.1.0 are set through `with_*` builders. Old `Ctx::new` / `Ctx::default` code still compiles.

## Events already stored

`cargo triad check --against previous.json` (and the model snapshot test) compares the current catalog with a committed one. It fails when an aggregate or event disappears, when an event is renamed without an upcaster chain, or when a new required field appears, unless `EventDecl` version increased and the registered upcasters reach that version from the previously stored version. Optional fields are not breaking. `TRIAD_UPDATE=1` refuses to overwrite a snapshot that contains a breaking event change unless `TRIAD_ACCEPT_BREAKING=1`. It also refuses when `CI` is set.

At runtime, `load` runs the same upcasters before `evolve`. A payload that cannot be brought forward is `triad.corrupt` and is not rewritten.

## Postgres

[ADR 0004](adr/0004-migrations.md) says who migrates what. From the next release on, a triad-rs migration works while servers on the previous release are still running, so upgrading one server at a time is supported.

0.1.0 recorded its two migrations in sqlx's `_sqlx_migrations`. 0.2.0 records migrations in `triad_schema_migrations` and does not read or write `_sqlx_migrations`. The SQL is idempotent (`IF NOT EXISTS`, `ADD COLUMN IF NOT EXISTS`).

On a database that 0.1.0 already migrated:

1. Leave the `_sqlx_migrations` rows in place. Your application's own sqlx migrations stay there too.
2. Call `PostgresStore::migrate()` once at startup, as before. It creates `triad_schema_migrations`, re-runs the idempotent SQL (including the event-log columns and `triad_log`), and records every embedded version, including `20261203000004` (checkpoints, idempotency, timers).
3. Deploy one process at a time. `migrate` holds a session advisory lock so two starters do not create the same table at once. That lock is not sqlx's.

New columns on `triad_events` (`schema_version`, `event_id`, `actor`, `tenant`, `correlation_id`, `causation_id`) default so old rows still load. `schema_version` defaults to 1.

Migration `20261204000005` (event ids and outbox) does three things on an existing database:

- It gives every event an id that is unique across `triad_events` and across `triad_log`: empty ids are backfilled, and duplicates from 0.1.0's per-process ids are replaced (the first row keeps its id). Then it adds unique indexes on both tables. On a large table, run it in a maintenance window; it rewrites only the rows that need a new id, but the index builds read everything.
- `triad_outbox` gains `log_position`, and `payload` becomes nullable. New rows store the position and read the payload through `triad_log`; old rows keep their payload. `pending_outbox` returns the payload either way. **A consumer that reads `triad_outbox.payload` with its own SQL must join `triad_log` on `log_position`** (or use `pending_outbox`).
- An index on `triad_outbox (published_at)` makes `prune_published_outbox` cheap.

`read_all` no longer skips an event whose transaction committed after a later one (0.1.0 could; see the CHANGELOG). Writers do not take a global lock. A reader stops at the first missing position and skips it only once Postgres can prove no open transaction could fill it. The dev dashboard's filtered log stops at that same open hole. A session left idle in a transaction holds readers there; set `idle_in_transaction_session_timeout` (see [infra.md](infra.md)).

Migration `20261205000008` adds indexes on `triad_log` for the dev dashboard (aggregate and stream, event type, recorded time, correlation, causation, event id). It does not rewrite a row. Creating the indexes is safe while a previous release is still writing.

The pool's 2-second acquire timeout is the other operational change. A readiness check that used to wait half a minute for a connection now fails in about 2 seconds.

## What did not move

Domain crates stay synchronous. `decide` and `evolve` are still pure. Idempotency, timers, projections and policies live in the runtime and the stores, not in the aggregate. Domain errors are not cached under an idempotency key. Timer `due_ms` is your clock, the same one you put in `Ctx.now_ms`.
