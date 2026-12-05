---
name: using-triad
description: Use whenever the user mentions triad-rs, triad-core, `decide`/`evolve` aggregates with `Spec` scenarios, `app()` registries, `*-triad` binaries (`describe`, `check`, `query`), `triad.model.json`, or asks to build a Rust backend where the domain model is the spec, the tests and the AI context. Entry point; points to the focused sub-skills (including discovery and migration).
---

# triad-rs

triad-rs is a pre-release Rust framework. You write a domain model once:

- an **aggregate** with pure `decide`/`evolve`;
- a **declaration** of its commands, events and errors;
- **scenarios** (given/when/then).

triad-rs turns that model into a test suite, a coverage gate and a JSON catalog for agents. Adapter crates turn it into an HTTP service with Postgres persistence and an outbox.

```text
domain crate (pure, sync)            adapters (async)                    tooling
Aggregate + Spec + app()  ──▶  Runtime + Store + triad-http  ──▶  bank-server / tasks-server
        │                                                          `cargo triad` (installed once): new/doctor/describe/check/query
        └── check (scenarios + gate) ──▶ cargo test, scripts/check.sh
```

## Which sub-skill

| Task | Skill |
|---|---|
| Write or change an aggregate (state, commands, events, errors, declaration, invariants) | `triad-aggregate` |
| Write scenarios, fix gate failures, reach strict coverage | `triad-scenarios` |
| Use `describe` / `check` / `query`, exit codes, JSON | `triad-cli` |
| HTTP, runtime, Postgres, outbox, Ministack, Docker, Terraform/AWS | `triad-infra` |
| A server-rendered UI: views, forms that send commands, live pages (`--with web`) | `triad-web` |
| Which tests exist; property tests and simulation (planned) | `triad-testing-sim` |
| Start from a vague idea: interview, event storming lite, glossary, first model | `triad-discovery` |
| Move an existing service over, one bounded context at a time | `triad-migration` |

## Golden rules

0. **Install, don't clone.** The tooling is `cargo install cargo-triad` (0.1.0 is on crates.io). A new project is `cargo triad new <name>`, which pins `triad-rs-core` and `triad-rs-cli`. Cloning triad-rs is for contributors. `cargo triad doctor` checks the setup.
1. **Orient before you edit.** Read `app()` in `src/lib.rs` (in this repository's examples: `examples/<app>/src/lib.rs`), then run `cargo triad describe --json --no-schemas` and `query uncovered_commands`.
2. **Domain code is pure and synchronous.** `decide` and `evolve` may not use tokio, axum or sqlx. Inside the triad-rs repository `scripts/check.sh` enforces that. A standalone project has no `scripts/check.sh`; keep the domain functions pure yourself. Async code in a multi-crate service goes in a crate marked `[package.metadata.triad] role = "adapter"`.
3. **Every command** is declared (`emits`, `errors`) and has scenarios. **Every declared error and event** is exercised (strict).
4. **Enums use serde's default external tagging.** The variant name is the wire name.
5. **Error codes** are `area.snake_case`, unique, and never `triad.*`.
6. **Never hand-edit `triad.model.json`.** Run `TRIAD_UPDATE=1 cargo test -p <app> --test snapshot` when that test exists. A breaking stored-event change needs `#[serde(default)]` or `EventDecl::version` plus `upcast_from`; `cargo triad check --against triad.model.json` reports it.
7. **Done, in the triad-rs repository,** means `scripts/check.sh` exits 0 and prints `ALL CHECKS PASSED`. **Done, in a project from `cargo triad new`,** means `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` and `cargo triad check --strict` all exit 0. With several model binaries, `cargo triad check --workspace --strict`.

## Minimal working shape

```rust
use triad_core::prelude::*;

impl Aggregate for Task {
    const NAME: &'static str = "Task";
    type Id = String;
    type Command = TaskCommand;   // enum, external tagging
    type Event = TaskEvent;       // enum
    type Error = TaskError;       // enum + DomainError::code()
    fn initial() -> Self { Self::default() }
    fn decide(&self, c: &TaskCommand, ctx: &Ctx) -> Result<Vec<TaskEvent>, TaskError> { /* pure */ }
    fn evolve(&mut self, e: &TaskEvent) { /* total */ }
    fn declaration() -> Declaration { /* commands, events, errors */ }
}
impl Spec for Task { fn scenarios() -> Vec<Scenario<Self>> { vec![/* … */] } }

pub fn app() -> App {
    App::new("tasks").runner("cargo triad")
        .aggregate::<Task>(Persistence::StateStored)
}
```

The full, compiling version is in `examples/tasks/src/lib.rs`, and `docs/tutorial.md` builds it step by step.

In this repository, projections, process managers, command idempotency and durable timers are in `triad-runtime` (`project`, `drive_policy`, `ExecuteOptions::idempotent`, `schedule` / `fire_due`). The HTTP header is `Idempotency-Key`. See `docs/patterns.md` and `examples/dunning`. Those APIs, `#[derive(Variants, DomainError)]`, `describe --openapi`, `mcp` and `check --against` are unreleased (0.2.0). They are not in the crates.io 0.1.0 crates. `cargo triad add` does not compile against a 0.1.0 pin.

## Not built yet: do not call or import

- `#[derive(Model)]` (use `#[derive(Variants)]` and `#[derive(DomainError)]`, which exist);
- `triad test` and `triad diff` (snapshot diffs and `check --against` exist);
- the `affected`, `path` and `explain_error` queries;
- MCP resources (the `mcp` server has tools only);
- `triad-test` (property tests) and `triad-sim`;
- AsyncAPI output (OpenAPI exists: `describe --openapi`, `GET /openapi.json`);
- a built-in identity system (`AggregateRoute::authorize` is the hook);
- SNS and other brokers;
- generated IaC.

If a task needs one, say so; see `docs/status.md`.
