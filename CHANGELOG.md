# Changelog

All notable changes to triad-rs are documented here. This file is generated
by [git-cliff](https://git-cliff.org) from Conventional Commits. It is not
published automatically.

## [0.2.0] — not published

Breaking relative to crates.io 0.1.0. Approved for release; Justin publishes it by hand ([docs/publishing.md](docs/publishing.md#the-020-release)). Details and the database steps are in [docs/upgrading.md](docs/upgrading.md).

### Breaking

- `ExecError::Panicked` (`triad.internal`). A panic in `decide` or `evolve` is this error and saves nothing.
- `ExecError::IdempotencyMismatch` and `StoreError::IdempotencyMismatch` (`triad.idempotency_mismatch`).
- `EventDecl` has an `upcasters` field. Struct literals that listed every field need it; `EventDecl::new` does not.
- `ExecuteOptions` has an `idempotency_key` field.
- `Policy::react` takes `&PolicyContext`. `Policy` was not in the published 0.1.0 crates.
- `PostgresStore::connect` waits at most 2 seconds for a pool connection (the sqlx default was 30 seconds).
- Migrations are recorded in `triad_schema_migrations`, not `_sqlx_migrations`. A 0.1.0 database upgrades by calling `migrate()`; the old rows stay, and the idempotent SQL runs again.
- `cargo triad new` from this binary pins `=0.2.0`. That version is not on crates.io yet.
- Event ids are UUIDv7 strings (they were process-local `<nanos>-<counter>`). Migration `20261204000005` dedupes old ids and adds unique indexes.
- `triad_outbox.payload` is nullable; new rows read it through `triad_log` via `log_position`. SQL that reads the outbox table directly must join the log (`pending_outbox` does).
- `LogRecord` has `recorded_at_ms`. A struct literal that named every field needs it. It is when the store recorded the event. `0` is a record rebuilt from a set-aside row.

### Fixed

- `read_all` could skip events: a transaction holding a lower `triad_log` position could commit after a reader had already moved past a higher one, so projections and policies lost those events for good (reproduced: 4 to 6 lost per 640 concurrent writes). Readers now stop at the first missing position and skip it only once Postgres can prove no open transaction could fill it: on first sight the reader takes a fresh transaction id, and skips once the oldest open transaction is newer than that id. (An earlier draft compared against the noted snapshot's `xmax`, which misses an open holder with a newer id; a test covers that order.) Writers do not take a global lock. `pg_current_xact_id()` runs before the log insert so the writer's id exists before `nextval`. The public `LOG_LOCK` constant is removed. A regression test with 16 concurrent writers never misses an event, and it fails on the next empty page once the writers have finished rather than after a long timeout. A rolled-back write leaves a hole that readers skip, and that rollback wakes them; an open transaction makes them wait, then continue after commit.
- `drive_policy` decoded log payloads without running upcasters, so a policy failed on events stored before a schema bump. It now upcasts, and `decode_record::<A>` does the same for `project` callbacks. It also writes one checkpoint per page for records that cause no effect, instead of one per record.
- Two commands with the same idempotency key could both pass the first lookup. The slower one then saw the committed state and returned a domain error instead of the stored result. It looks the key up again before returning that error.

### Added

- Declared projections (`Projection`, `ProjectionScenario`, `Lifecycle::Background` / `OnRequest`). `Lifecycle::Inline` is refused at registration: the fold does not share the command transaction. A projection runner (one advisory lock per projection across processes, taken before table changes and replay; checkpoint in the same transaction as the rows; set-aside events; wake on `Store::changes`) and two ways to change a row. Way 2 bumps `VERSION` and switches when the new rows have caught up; a typed query returns `503 triad.projection_rebuilding` until then. Way 1 (alter and replay) is off unless `TRIAD_PROJECTION_AUTO_MIGRATE=1`, column drops are a further opt-in, and a table triad did not create is never altered.
- Declared queries (`QueryDecl`): a catalog entry, a scenario, and a form on the dev dashboard. HTTP mounting is explicit (`Api::query` / `Api::query_route`, with authorize and parameter scope). `.by_key` loads one row. `examples/bank` reads `AccountBalance` through `GET /accounts/{id}/balance`.
- Event upcasting, and `cargo triad check --against` for stored-event changes.
- Global `triad_log` (position, event id, actor, tenant, correlation, causation) and `read_all`.
- `project` / `reset_projection` (checkpoint, lag, rebuild) and `drive_policy`.
- Transactional idempotency keys, including the HTTP `Idempotency-Key` header.
- `schedule` / `fire_due` on the caller's clock, in memory and Postgres.
- `examples/dunning`: a subscription, a dunning process, and a trial-end timer.
- Postgres tests in CI, including migration coexistence and the 0.1.0 upgrade.
- `#[derive(Variants)]` and `#[derive(DomainError)]` (crate `triad-rs-macros`, re-exported by `triad-core`), with `Declaration::command_docs_of`, `events_of` and `errors_of`.
- `triad_http::Api`: one builder for every aggregate route, `GET /model`, `GET /openapi.json`, and an opt-in dev dashboard at `/_triad`.
- The dev dashboard explorer at `/_triad/x` (streams, queries, projection rows, the log, and a causation trace). Migration `20261205000008` adds indexes on `triad_log` for those pages. It does not rewrite a row.
- `describe --openapi` (OpenAPI 3.1) and `describe --mermaid`; `triad_core::openapi` and `triad_core::mermaid`.
- `triad mcp` / `cargo triad mcp`: an MCP server exposing describe, check and query as tools.
- A `triad.command` tracing span around every command.
- `cargo triad add aggregate`, `cargo triad new --with http[,postgres]`, `cargo triad dev`.
- `PostgresStore::prune_published_outbox`.
- `triad-rs-web` (new crate): a server-rendered UI adapter built on Maud and Datastar. Form posts are decoded as commands with the catalog's command schema, a form contract check catches forms that drift from the model, and live views stream over SSE. Includes CSP and same-site checks and the vendored Datastar 1.0.4 bundle. `examples/bank-web` uses it, and `cargo triad new --with web` adds a web binary.
- `Store::changes`: a wake-up signal when the global log changes. `MemoryStore` signals after each write; `PostgresStore` forwards `NOTIFY` from a trigger on `triad_log`. It is only a hint: readers still catch up through `read_all`.

### Changed

- The dev dashboard log tab shows the projection lag, and `waiting at position N` when a reader is stopped on a gap. Set `idle_in_transaction_session_timeout` so a session left idle in a transaction cannot hold readers there forever.
- Released triad-rs migrations are checksummed (`migrations.sha256`, refreshed with `TRIAD_UPDATE=1`). `scripts/check.sh` rejects `DROP`, `RENAME`, `ALTER ... TYPE` (the `COLUMN` keyword is optional), `SET NOT NULL`, `ADD COLUMN ... NOT NULL` without `DEFAULT`, `DELETE`, `TRUNCATE`, `UPDATE ... payload`, `CREATE UNIQUE INDEX` and `ADD CONSTRAINT` in a migration added after the baseline, unless the file contains `-- triad-migration: reviewed`. See [CONTRIBUTING.md](CONTRIBUTING.md#adding-a-triad-rs-migration) and [ADR 0004](docs/adr/0004-migrations.md).

### Performance

- `Runtime::with_state_cache`: event-sourced loads read only the events since the cached version.
- Declarations are built once per runtime instead of once per stored event.
- Events are serialized once per command, and the state is serialized only when it is stored.
- Postgres writes batch all of a command's events: one statement for `triad_events`, one for `triad_log` plus `triad_outbox` (2.3× faster for a 10-event append; a 1-event append is unchanged).

## [Unreleased]

### Bug Fixes

- **cargo-triad:** Correct the default-source e2e test


### Build

- **docker:** Add a distroless image and Compose stack for the bank example

- Include the root LICENSE when packaging each crate


### CI

- Add docs, Postgres and Ministack smoke jobs to the check workflow

- Add a Conventional Commits check and git-cliff changelog config


### Documentation

- Add the install-first guides, tutorial, discovery and migration

- Add the MIT license, matching TriadJS

- Install from the default branch; drop the docs-examples caveat

- Refresh CHANGELOG.md for the latest conventional commits


### Features

- **runtime:** Add async Store port, MemoryStore and fail-closed Runtime

- **store-postgres:** Add Postgres store with events, state rows and an outbox

- **http:** Add axum routes and problem+json errors for aggregates

- **examples:** Add bank-server, local-ministack and the tasks tutorial app

- **aws-deploy:** Add Terraform for ECS Fargate, RDS, ALB, SQS and S3

- **cargo-triad:** Add the cargo triad installable subcommand

- **plugin:** Add the Claude Code plugin with skills and slash commands


### Miscellaneous

- Add publish-ready crate metadata and a dry-run-only release workflow

- Set the workspace version to 0.1.0


### Refactor

- Rename crates to triad-rs-* so they can be published ([breaking])


### Testing

- **cargo-triad:** Expect package= in generated path dependencies


