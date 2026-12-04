# What works today, and what is planned

triad-rs 0.1.0 is published to crates.io. This repository is 0.2.0 and is **not published**; the API is still 0.x, so it can change. Every other page uses the three labels below and links here. Changes on a branch are not a release until they are published; do not `cargo publish` unless asked. Breaking changes from 0.1.0 are in [upgrading.md](upgrading.md).

- **Works today** means the feature is in this repository, documented with output from a real run, and verified — either by `scripts/check.sh` (fmt, clippy `-D warnings`, tests, dependency denylist) or **manually**, as the row itself says. A 'verified manually' row is still works-today; it is not covered by CI until that job has actually run on GitHub.
- **Written, not yet run** means the files exist and have been checked statically (hadolint, `compose config`, `terraform fmt`/`validate`, trivy), but the containers have never been built or started and the Terraform has never been applied. Do not treat these as verified.
- **Planned** means it is in [DESIGN.md](../design/DESIGN.md) §13 and **does not exist yet**. Do not write code that expects it.

Last checked against the code: 2026-12-04.

## Works today

| Area | What | Where |
|---|---|---|
| Domain core | `Aggregate` (`decide`/`evolve`, `declaration`, `invariants`, `replay_checked`), `Spec` scenarios, `App` registry, `Ctx` | `crates/triad-core` (package `triad-rs-core`) |
| Derives | `#[derive(Variants)]` (variant-name constants and docs for command and event enums) and `#[derive(DomainError)]` (`#[triad(code, http, hint)]` per variant), feeding `Declaration::command_docs_of` / `events_of` / `errors_of`. Used by `examples/ledger` | `crates/triad-macros` (package `triad-rs-macros`, re-exported by `triad-core`) |
| Generated docs | `triad_core::openapi::document` (OpenAPI 3.1; the bank, ledger and tasks documents pass `openapi-spec-validator`) and `triad_core::mermaid::flowchart` | `triad-core` |
| Catalog | Machine-readable model (`catalog_version` 1), JSON schemas, model hash, sliced queries | `triad-core::catalog` |
| Gate | `check`: runs every scenario, enforces declarations, coverage, error-code rules, TODO stubs; lenient and strict modes | `triad-core::check` |
| CLI | Per-app `triad` binary: `describe` (also `--openapi`, `--mermaid`), `check`, `query list_aggregates` / `uncovered_commands` / `scenarios_for`, `help`, and `mcp`, an MCP server on stdio exposing those as tools | `crates/triad-cli` (package `triad-rs-cli`) |
| `cargo triad` | Installable Cargo subcommand: `cargo install cargo-triad` (0.1.0 is on crates.io). `cargo triad new` scaffolds a project whose `triad-rs-*` dependencies are pinned to that version (`--version X.Y.Z` pins `=X.Y.Z`; `--git` remains for a checkout). `new --with http[,postgres]` adds an HTTP server binary, `new --with web` a server-rendered UI. `add aggregate NAME` writes an aggregate that passes the gate and registers it. `dev` reruns the gate on every change and restarts the web app or the server. `doctor`, and passthrough of `describe`/`check`/`query`/`mcp`. `check --against FILE` flags breaking stored-event changes. `--workspace` runs every model binary. Covered by unit and end-to-end tests (the generated server is built in the tests; `dev` was smoke-tested manually) | `crates/cargo-triad` |
| Snapshot | Committed `triad.model.json` compared in a test | `examples/*/tests/snapshot.rs` |
| Runtime | Async `Runtime` over a `Store` port. It reads persistence, allowed events and errors from the catalog, fails closed on undeclared behaviour and invariant breaks, uses optimistic concurrency, catches panics in `decide`/`evolve` as `triad.internal`, upcasts stored events, retries conflicts or requires an expected version, stores idempotency keys with the commit, runs projections (`project` and declared projections), policies (`drive_policy`) and timers (`schedule` / `fire_due`), traces every command in a `triad.command` span, and with `with_state_cache` reads only new events for a cached stream | `crates/triad-runtime` |
| Projections | A declared `Projection`: pure `key`/`apply`, scenarios, background and on-request lifecycles, the shared JSON table or a table created from the row type. `Lifecycle::Inline` is refused at registration (the fold cannot share the command transaction without changing append). The runner holds one advisory lock per projection across processes, takes it before any table change or replay, commits rows and the checkpoint together, sets a failing event aside per stream (`list`/`retry`/`drop`), wakes on `Store::changes` with a slow poll, and rebuilds. A background or on-request read waits while `read_all` is stopped on an open log gap, then continues when that gap commits or is skipped. Way 1 (alter and replay) is off unless `TRIAD_PROJECTION_AUTO_MIGRATE=1`; dropping a column is a further opt-in, and a table triad did not create is never altered. Way 2 bumps `VERSION`, rebuilds beside, then switches. `examples/bank` uses `AccountBalance` | `triad-core`, `triad-runtime`, `triad-store-postgres` |
| Queries | A declared `QueryDecl` names the projection, the parameters and a pure function. The gate asks for a scenario whether or not HTTP serves the query. `Api::query` / `Api::query_route` mount the GET, with an authorize hook and a parameter scope. `.by_key` reads one row. A query whose projection is rebuilding returns `503 triad.projection_rebuilding` instead of decoding the old row as the new type. `describe --openapi` includes declared queries; the server document includes mounted ones. The dev dashboard has a form. `examples/bank` serves `GET /accounts/{id}/balance` | `triad-core`, `triad-http` |
| Stores | `MemoryStore`; `PostgresStore` (sqlx, rustls, embedded migrations in `triad_schema_migrations`, transactional outbox, global `triad_log`, checkpoints, idempotency, timers, 2-second pool acquire timeout). Writers do not take a global log lock. `read_all` stops at a missing position and skips it only once Postgres can prove no open transaction could fill it; a rollback wakes waiting readers. The dev dashboard shows "waiting at position N" next to the projection lag. The write benchmark has not been re-run since the lock was removed. Event ids are UUIDv7 with unique indexes. A command's events are written in one batched statement per table. `prune_published_outbox` deletes old published rows. Postgres tests run in CI against postgres:17 and were also run locally on PostgreSQL 16, including an upgrade from a 0.1.0 database | `crates/triad-runtime`, `crates/triad-store-postgres` |
| HTTP | `Api` builder: axum routes per aggregate (`POST /{base}/{id}/commands`, `GET /{base}/{id}`) at default plural paths, `GET /model`, `GET /openapi.json`, and an opt-in, unauthenticated dev dashboard at `/_triad` (checked in a headless browser). Declared queries are mounted only with `Api::query` / `query_route` (`authorize`, `scope`). The log tab shows projection lag and "waiting at position N" when a reader is stopped on a gap. problem+json with declared statuses and hints. `AggregateRoute::authorize` / `map_id` supply a `Ctx` and a tenant-scoped id. `x-expected-version` is the caller's optimistic version. `Idempotency-Key` is the command key. 409 and 503 send `Retry-After` | `crates/triad-http` |
| Web UI | `triad-rs-web`: Maud views, Datastar forms decoded into commands with the catalog's schema, live views over gzip SSE (one render per changed aggregate, woken by `Store::changes`: a watch channel in `MemoryStore`, `LISTEN`/`NOTIFY` in Postgres), a form check against the catalog (`WebApp::assert_forms`), CSP and a same-site check on commands, the vendored Datastar 1.0.4 bundle (checksum tested), dev auto-reload. `examples/bank-web` and `cargo triad new --with web`. Covered by integration tests, a generated-project e2e test, and **verified manually** in Chromium with two windows (`examples/bank-web/e2e/smoke.mjs`). Guide: [web.md](web.md) | `crates/triad-web` (package `triad-rs-web`), `examples/bank-web` |
| Example service | `bank-server`: memory/Postgres, outbox relay to SQS, export to S3, `/healthz` `/readyz`, JSON logs, graceful shutdown | `examples/bank-server` |
| Local AWS | Ministack scripts and smoke test (S3 + SQS). **Verified manually** (memory and Postgres); a CI smoke job is in the workflow but has not run on GitHub yet | `examples/local-ministack` |
| AI agents | `AGENTS.md`, `CLAUDE.md`, Claude Code plugin (skills + commands) | `plugin/`, [skills.md](skills.md) |

## Written, not yet run

| Area | What | Where |
|---|---|---|
| Containers | Dockerfile (static musl, distroless, non-root) and Compose (app + Postgres + Ministack). hadolint and `compose config` pass; the image has never been built and the stack has never been started | `examples/docker` |
| AWS | Terraform: VPC, private RDS, Secrets Manager, ECS Fargate, ALB, SQS, S3, scoped IAM. `terraform fmt`/`validate` and a trivy config scan pass; the stack has never been applied | `examples/aws-deploy` |

## Known limits of what works today

- **No built-in authentication.** `AggregateRoute::authorize` is the hook. The default `x-actor` / `x-tenant` headers are not authenticated.
- **Idempotency stores successes only.** `Idempotency-Key` / `ExecuteOptions::idempotent` replays a committed result. A domain error is not cached, keys do not expire, and `apply` / `fire` must tolerate at-least-once delivery. See [patterns.md](patterns.md).
- **Conflict retry is opt-in.** `ExecuteOptions::retrying` retries a race. Without it, concurrent writers of *different* commands get `409 triad.conflict` and the client retries. The same idempotency key does not. State-stored rows conflict on the whole aggregate.
- Outbox delivery is **at-least-once**, and `mark_published` is global (one consumer). Projections use `read_all`, not the outbox.
- Commands, events and the declaration's `emits` / `errors` lists are written by hand. The derives remove repeated names, docs and error metadata; `#[derive(Model)]` is planned.
- The state cache is per process and in memory. Persistent snapshots are planned; without the cache, a command replays the whole stream.
- The dev dashboard has no auth and shows every stored event. Mount it only on a developer machine.
- **Web UI:** forms cannot send nested objects, lists or files (multipart is refused). A store without a global log serves pages and forms but not live updates. Load has not been measured yet.
- The MCP server offers tools only (no resources or prompts), and runs over stdio only.
- **0.1.0 is on crates.io** (`cargo install cargo-triad` installs that release). This tree is 0.2.0 and is not published. A `cargo-triad` built from it pins `=0.2.0`, which crates.io cannot resolve until a release; use `--version 0.1.0` or `--git` until then. The packages are `triad-rs-core`, `triad-rs-cli`, `triad-rs-runtime`, `triad-rs-http`, `triad-rs-store-postgres`, `triad-rs-web` and `cargo-triad` (see [publishing.md](publishing.md#crate-names)); `use triad_core` is unchanged. `cargo add triad-core` still fetches an unrelated crate.
- The domain crate is pure and synchronous by rule (the denylist enforces it inside this repository). All async code lives in adapter crates. A standalone project does not run that denylist; keep the domain crate free of tokio/sqlx/axum yourself.

## Planned (not built)

The milestone names come from [DESIGN.md §13](../design/DESIGN.md):

| Feature | Milestone |
|---|---|
| `#[derive(Model)]` generating the whole declaration (`Variants` / `DomainError` exist) | M1a |
| Web UI: time travel ("state at version N") in the dev dashboard, `cargo triad query ui_for`, measured round trips and live updates under load | After [ADR 0001](adr/0001-web-adapter-axum-maud-datastar.md) |
| Property tests (`triad-test`, proptest state machines) | M1a |
| `affected` / `path` / `explain_error` queries, generated `AGENTS.md`, `triad test --json`, Gherkin output | M1a |
| Erased dispatch, store test kit | M1b–M1c |
| A dev loop that starts Postgres and emulators from code (`cargo triad dev` exists without them), `triad diff`, MCP resources; publishing 0.2.0 to crates.io (needs a decision; [publishing.md](publishing.md)) | M1c |
| Persistent snapshots | M1c |
| Generated docs site (OpenAPI and Mermaid output exist; projections and process managers exist, see [patterns.md](patterns.md)) | M2a |
| `triad-bus` (broker abstraction), AsyncAPI, SNS fan-out | M2b |
| Deterministic simulation (`triad-sim`, the `triad-testing-sim` skill describes today's substitutes) | M2c |
| IaC **generated** from the model (today's Terraform is hand-written) | M3 |
