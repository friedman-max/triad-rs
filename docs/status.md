# What works today, and what is planned

triad-rs is pre-release: there is no published crate and no stable API. Every other page uses the three labels below and links here.

- **Works today** means the feature is in this repository, documented with output from a real run, and verified — either by `scripts/check.sh` (fmt, clippy `-D warnings`, tests, dependency denylist) or **manually**, as the row itself says. A 'verified manually' row is still works-today; it is not covered by CI until that job has actually run on GitHub.
- **Written, not yet run** means the files exist and have been checked statically (hadolint, `compose config`, `terraform fmt`/`validate`, trivy), but the containers have never been built or started and the Terraform has never been applied. Do not treat these as verified.
- **Planned** means it is in [DESIGN.md](DESIGN.md) §13 and **does not exist yet**. Do not write code that expects it.

Last checked against the code: 2026-12-03 (branch `docs-examples`).

## Works today

| Area | What | Where |
|---|---|---|
| Domain core | `Aggregate` (`decide`/`evolve`, `declaration`, `invariants`, `replay_checked`), `Spec` scenarios, `App` registry, `Ctx` | `crates/triad-core` (package `triad-rs-core`) |
| Catalog | Machine-readable model (`catalog_version` 1), JSON schemas, model hash, sliced queries | `triad-core::catalog` |
| Gate | `check`: runs every scenario, enforces declarations, coverage, error-code rules, TODO stubs; lenient and strict modes | `triad-core::check` |
| CLI | Per-app `triad` binary: `describe`, `check`, `query list_aggregates` / `uncovered_commands` / `scenarios_for`, `help` | `crates/triad-cli` (package `triad-rs-cli`) |
| `cargo triad` | Installable Cargo subcommand: `cargo install --git ... cargo-triad` (tested into a temp root, with `gh auth setup-git` and with `CARGO_NET_GIT_FETCH_WITH_CLI=true`), `cargo triad new` (standalone scaffold; git or path source), `doctor`, and passthrough of `describe`/`check`/`query` with the exit code. Covered by unit and end-to-end tests | `crates/cargo-triad` |
| Snapshot | Committed `triad.model.json` compared in a test | `examples/*/tests/snapshot.rs` |
| Runtime | Async `Runtime` over a `Store` port. It reads persistence, allowed events and errors from the catalog, fails closed on undeclared behaviour and invariant breaks, and uses optimistic concurrency | `crates/triad-runtime` |
| Stores | `MemoryStore`; `PostgresStore` (sqlx, rustls, embedded migrations, transactional outbox). Postgres tests were **verified manually** against PostgreSQL 17; a CI Postgres service is in the workflow but has not run on GitHub yet | `crates/triad-runtime`, `crates/triad-store-postgres` |
| HTTP | axum routes per aggregate (`POST /{base}/{id}/commands`, `GET /{base}/{id}`), `GET /model`, problem+json with declared statuses and hints | `crates/triad-http` |
| Example service | `bank-server`: memory/Postgres, outbox relay to SQS, export to S3, `/healthz` `/readyz`, JSON logs, graceful shutdown | `examples/bank-server` |
| Local AWS | Ministack scripts and smoke test (S3 + SQS). **Verified manually** (memory and Postgres); a CI smoke job is in the workflow but has not run on GitHub yet | `examples/local-ministack` |
| AI agents | `AGENTS.md`, `CLAUDE.md`, Claude Code plugin (skills + commands) | `plugin/`, [skills.md](skills.md) |

## Written, not yet run

| Area | What | Where |
|---|---|---|
| Containers | Dockerfile (static musl, distroless, non-root) and Compose (app + Postgres + Ministack). hadolint and `compose config` pass; the image has never been built and the stack has never been started | `examples/docker` |
| AWS | Terraform: VPC, private RDS, Secrets Manager, ECS Fargate, ALB, SQS, S3, scoped IAM. `terraform fmt`/`validate` and a trivy config scan pass; the stack has never been applied | `examples/aws-deploy` |

## Known limits of what works today

- **No authentication or authorization** anywhere. `x-actor` is an unauthenticated header.
- **No idempotency keys.** A retried HTTP request can run a command twice.
- **No retry on conflict.** Concurrent writers get `409 triad.conflict`; the client retries.
- Outbox delivery is **at-least-once**, and the relay publishes to SQS only.
- Commands and events are written by hand. `#[derive(Model)]` is planned.
- `cargo triad` installs from git only. The crates are **not published to crates.io** (so `cargo install cargo-triad` does not work yet). The packages are `triad-rs-core`, `triad-rs-cli`, `triad-rs-runtime`, `triad-rs-http`, `triad-rs-store-postgres` and `cargo-triad` (see [publishing.md](publishing.md#crate-names)); `use triad_core` is unchanged. `cargo add triad-core` would still fetch an unrelated crate. `cargo triad new --version` is refused until publication.
- The scaffold has no HTTP server or Postgres template yet; those are shown in the tutorial and `examples/tasks-server`.
- The domain crate is pure and synchronous by rule (the denylist enforces it). All async code lives in adapter crates.

## Planned (not built)

The milestone names come from [DESIGN.md §13](DESIGN.md):

| Feature | Milestone |
|---|---|
| `#[derive(Model)]` generating declarations | M1a |
| Property tests (`triad-test`, proptest state machines) | M1a |
| `affected` / `path` / `explain_error` queries, generated `AGENTS.md`, `triad test --json`, Gherkin output | M1a |
| Id/envelope/erased dispatch, idempotency, store test kit | M1b–M1c |
| `triad dev` (local stack from code), `triad diff`, MCP shim; publishing to crates.io (needs a decision; [publishing.md](publishing.md)) | M1c |
| Projections, process managers, OpenAPI, Mermaid/docs output | M2a |
| `triad-bus` (broker abstraction), AsyncAPI, SNS fan-out | M2b |
| Deterministic simulation (`triad-sim`, the `triad-testing-sim` skill describes today's substitutes) | M2c |
| IaC **generated** from the model (today's Terraform is hand-written) | M3 |
