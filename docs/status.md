# What works today, and what is planned

triad-rs 0.1.0 is published to crates.io. The API is still 0.x, so it can change. Every other page uses the three labels below and links here. Changes on a branch are not a release until they are published; do not `cargo publish` unless asked.

- **Works today** means the feature is in this repository, documented with output from a real run, and verified — either by `scripts/check.sh` (fmt, clippy `-D warnings`, tests, dependency denylist) or **manually**, as the row itself says. A 'verified manually' row is still works-today; it is not covered by CI until that job has actually run on GitHub.
- **Written, not yet run** means the files exist and have been checked statically (hadolint, `compose config`, `terraform fmt`/`validate`, trivy), but the containers have never been built or started and the Terraform has never been applied. Do not treat these as verified.
- **Planned** means it is in [DESIGN.md](DESIGN.md) §13 and **does not exist yet**. Do not write code that expects it.

Last checked against the code: 2026-12-03.

## Works today

| Area | What | Where |
|---|---|---|
| Domain core | `Aggregate` (`decide`/`evolve`, `declaration`, `invariants`, `replay_checked`), `Spec` scenarios, `App` registry, `Ctx` | `crates/triad-core` (package `triad-rs-core`) |
| Catalog | Machine-readable model (`catalog_version` 1), JSON schemas, model hash, sliced queries | `triad-core::catalog` |
| Gate | `check`: runs every scenario, enforces declarations, coverage, error-code rules, TODO stubs; lenient and strict modes | `triad-core::check` |
| CLI | Per-app `triad` binary: `describe`, `check`, `query list_aggregates` / `uncovered_commands` / `scenarios_for`, `help` | `crates/triad-cli` (package `triad-rs-cli`) |
| `cargo triad` | Installable Cargo subcommand: `cargo install cargo-triad` (0.1.0 is on crates.io). `cargo triad new` scaffolds a project whose `triad-rs-*` dependencies are pinned to that version (`--version X.Y.Z` pins `=X.Y.Z`; `--git` remains for a checkout). `doctor`, and passthrough of `describe`/`check`/`query`. `check --against FILE` flags breaking stored-event changes. `--workspace` runs every model binary. Covered by unit and end-to-end tests | `crates/cargo-triad` |
| Snapshot | Committed `triad.model.json` compared in a test | `examples/*/tests/snapshot.rs` |
| Runtime | Async `Runtime` over a `Store` port. It reads persistence, allowed events and errors from the catalog, fails closed on undeclared behaviour and invariant breaks, uses optimistic concurrency, catches panics in `decide`/`evolve` as `triad.internal`, upcasts stored events, and can retry conflicts or require an expected version | `crates/triad-runtime` |
| Stores | `MemoryStore`; `PostgresStore` (sqlx, rustls, embedded migrations in `triad_schema_migrations`, transactional outbox, global `triad_log`, 2-second pool acquire timeout). `read_all` pages the log. Postgres tests were **verified manually** against PostgreSQL 17; a CI Postgres service is in the workflow but has not run on GitHub yet | `crates/triad-runtime`, `crates/triad-store-postgres` |
| HTTP | axum routes per aggregate (`POST /{base}/{id}/commands`, `GET /{base}/{id}`), `GET /model`, problem+json with declared statuses and hints. `AggregateRoute::authorize` / `map_id` supply a `Ctx` and a tenant-scoped id. `x-expected-version` is the caller's optimistic version. 409 and 503 send `Retry-After` | `crates/triad-http` |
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
- **No HTTP idempotency keys.** A retried request can run a command twice. The supported pattern is a key inside the command that `decide` remembers; see [patterns.md](patterns.md).
- **Conflict retry is opt-in.** `ExecuteOptions::retrying` retries a race. Without it, concurrent writers get `409 triad.conflict` and the client retries. State-stored rows conflict on the whole aggregate.
- Outbox delivery is **at-least-once**, and `mark_published` is global (one consumer). Projections use `read_all`, not the outbox.
- Commands and events are written by hand. `#[derive(Model)]` is planned.
- **0.1.0 is on crates.io** (`cargo install cargo-triad` works). The packages are `triad-rs-core`, `triad-rs-cli`, `triad-rs-runtime`, `triad-rs-http`, `triad-rs-store-postgres` and `cargo-triad` (see [publishing.md](publishing.md#crate-names)); `use triad_core` is unchanged. `cargo add triad-core` still fetches an unrelated crate. `cargo triad new` pins `=0.1.0` (or `--version X.Y.Z`). Later commits in this repository are not published until someone cuts a release.
- The scaffold has no HTTP server or Postgres template yet; those are shown in the tutorial and `examples/tasks-server`.
- The domain crate is pure and synchronous by rule (the denylist enforces it inside this repository). All async code lives in adapter crates. A standalone project does not run that denylist; keep the domain crate free of tokio/sqlx/axum yourself.
- Process managers and projections are a pattern plus `read_all` / `Policy`, not a hosted runner. See [patterns.md](patterns.md).

## Planned (not built)

The milestone names come from [DESIGN.md §13](DESIGN.md):

| Feature | Milestone |
|---|---|
| `#[derive(Model)]` generating declarations | M1a |
| Property tests (`triad-test`, proptest state machines) | M1a |
| `affected` / `path` / `explain_error` queries, generated `AGENTS.md`, `triad test --json`, Gherkin output | M1a |
| Id/envelope/erased dispatch, idempotency, store test kit | M1b–M1c |
| `triad dev` (local stack from code), `triad diff`, MCP shim; publishing to crates.io (needs a decision; [publishing.md](publishing.md)) | M1c |
| Hosted projection runtime, process-manager runner, OpenAPI, Mermaid/docs output (`read_all`, `Policy` and the process-as-aggregate pattern exist; see [patterns.md](patterns.md)) | M2a |
| `triad-bus` (broker abstraction), AsyncAPI, SNS fan-out | M2b |
| Deterministic simulation (`triad-sim`, the `triad-testing-sim` skill describes today's substitutes) | M2c |
| IaC **generated** from the model (today's Terraform is hand-written) | M3 |
