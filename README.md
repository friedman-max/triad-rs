# triad-rs

**Write your domain model once, as ordinary Rust: aggregates, commands, events, errors and scenarios. The tests, the coverage gate, the HTTP API and its OpenAPI document, and your AI agent's context all come from it, and none of them can drift from it.**

> **Pre-1.0.** 0.1.0 is on crates.io; this repository is 0.2.0 and not yet published ([what changed](docs/upgrading.md)). MSRV 1.85. [docs/status.md](docs/status.md) lists exactly what works today, what is written but not yet run, and what is planned.

triad-rs is for event-sourced and state-stored services built the domain-driven way: a `decide` function turns a command into events or a coded error, `evolve` folds events into state, and both are pure. Around that core, a **declaration** says what each command may emit and which errors it may return, and **scenarios** say what it does. The runtime refuses anything undeclared, and `cargo triad check --strict` fails while any command, event or error has no scenario.

## Taste of it

```rust
use triad_core::prelude::*;

/// A to-do item.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Todo {
    pub title: String,
    pub done: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema, Variants)]
pub enum TodoCommand {
    /// Add the item.
    Add { title: String },
    /// Tick it off.
    Complete,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema, Variants)]
pub enum TodoEvent {
    /// The item was added.
    Added { title: String },
    /// The item was ticked off.
    Completed { at_ms: i64 },
}

#[derive(Clone, Debug, PartialEq, thiserror::Error, Serialize, JsonSchema, DomainError)]
pub enum TodoError {
    #[error("no such item")]
    #[triad(code = "todo.not_found", http = 404, hint = "Send Add first.")]
    NotFound,
    #[error("already done")]
    #[triad(code = "todo.already_done", http = 409)]
    AlreadyDone,
}

impl Aggregate for Todo {
    const NAME: &'static str = "Todo";
    type Id = String;
    type Command = TodoCommand;
    type Event = TodoEvent;
    type Error = TodoError;

    fn initial() -> Self {
        Self::default()
    }

    // Pure: state + command + context in, events or a coded error out. No IO, no clock.
    fn decide(&self, command: &TodoCommand, ctx: &Ctx) -> Result<Vec<TodoEvent>, TodoError> {
        match command {
            TodoCommand::Add { title } => Ok(vec![TodoEvent::Added { title: title.clone() }]),
            TodoCommand::Complete if self.title.is_empty() => Err(TodoError::NotFound),
            TodoCommand::Complete if self.done => Err(TodoError::AlreadyDone),
            TodoCommand::Complete => Ok(vec![TodoEvent::Completed { at_ms: ctx.now_ms }]),
        }
    }

    fn evolve(&mut self, event: &TodoEvent) {
        match event {
            TodoEvent::Added { title } => self.title.clone_from(title),
            TodoEvent::Completed { .. } => self.done = true,
        }
    }

    // The contract: what each command may emit and which errors it may return.
    fn declaration() -> Declaration {
        use {TodoCommand as C, TodoError as Err, TodoEvent as E};
        Declaration::new()
            .command(CommandDecl::new(C::ADD).emits([E::ADDED]))
            .command(
                CommandDecl::new(C::COMPLETE)
                    .emits([E::COMPLETED])
                    .errors([Err::NOT_FOUND, Err::ALREADY_DONE]),
            )
            .command_docs_of::<C>()
            .events_of::<E>()
            .errors_of::<Err>()
    }
}

impl Spec for Todo {
    fn scenarios() -> Vec<Scenario<Self>> {
        use {TodoCommand as C, TodoError as Err, TodoEvent as E};
        let added = || E::Added { title: "Buy milk".into() };
        vec![
            Self::scenario("Add an item")
                .when(C::Add { title: "Buy milk".into() })
                .then_events([added()]),
            Self::scenario("Complete records the time")
                .given([added()])
                .at(1_700_000_000_000)
                .when(C::Complete)
                .then_events([E::Completed { at_ms: 1_700_000_000_000 }]),
            Self::scenario("Completing twice is rejected")
                .given([added(), E::Completed { at_ms: 1 }])
                .when(C::Complete)
                .then_error(Err::ALREADY_DONE),
            Self::scenario("Completing a missing item is rejected")
                .when(C::Complete)
                .then_error(Err::NOT_FOUND),
        ]
    }
}

/// The registry: every aggregate, and how it is stored.
pub fn app() -> App {
    App::new("todo").aggregate::<Todo>(Persistence::EventSourced)
}

#[test]
fn spec() {
    triad_core::assert_passes(&app()); // every scenario, plus the strict coverage gate
}
```

From this one file (CI compiles it from this README):

| You get | With |
|---|---|
| **Tests**: every scenario runs as a test | `cargo test` |
| **A coverage gate** that fails on a command, event or error with no scenario, and prints a stub to paste | `cargo triad check --strict` |
| **A catalog** of the model for people and agents: commands, events, errors with HTTP status and hint, invariants, scenarios, JSON Schemas | `cargo triad describe [--json]` |
| **An HTTP API** with problem+json errors that use the declared statuses and hints | `triad_http::Api::new(runtime).aggregate::<Todo>().build()` |
| **OpenAPI 3.1** for that API, and a **Mermaid** diagram of the model | `cargo triad describe --openapi`, `--mermaid`, `GET /openapi.json` |
| **Persistence**: in memory or Postgres, event-sourced or state-stored, with a transactional outbox | `triad-runtime`, `triad-store-postgres` |
| **A dev dashboard** to browse the model, send commands and watch the event log | `Api::dev_dashboard()` → `/_triad` |
| **Context for AI agents**: the same catalog as an MCP server, plus `AGENTS.md` and skills | `cargo triad mcp` |

Change a variant name and the declaration stops compiling. Add a command without a scenario and the gate fails. Return an undeclared error and the runtime refuses to store anything. That is the "cannot drift" part.

## Quick start

You need Rust (via [rustup](https://rustup.rs)). No database, no Docker, no clone.

```sh
cargo install cargo-triad
cargo triad new my-app && cd my-app
cargo triad check
```

```text
6 scenarios, 0 failed, PASS
```

Then:

```sh
cargo triad describe                      # the model, as text (add --json for tools)
cargo triad query uncovered_commands      # the to-do list: commands with no scenario
cargo triad add aggregate Invoice         # a second aggregate that already passes the gate
cargo triad dev                           # rerun the gate on every save
```

`cargo triad new my-api --with http` also writes a server: run `cargo run --bin server`, then open <http://127.0.0.1:3000/_triad>. `--with web` writes a server-rendered UI where every form is a command and pages update live ([web.md](docs/web.md)). (`--with`, `add` and `dev` are 0.2.0 features: until 0.2.0 is published, install `cargo-triad` from a clone; [quickstart](docs/quickstart.md) has the details.)

The [quickstart](docs/quickstart.md) continues with adding a command and watching the gate catch what you forgot (10 minutes). The [tutorial](docs/tutorial.md) builds a service from an empty crate to HTTP and Postgres (45 minutes).

## Why triad-rs

| You need | Usual Rust stack | triad-rs |
|---|---|---|
| Aggregates and an event store | cqrs-es, or hand-rolled with sqlx | `Aggregate` + `MemoryStore` / `PostgresStore` |
| Given/when/then tests | a test fixture per aggregate | `Spec::scenarios()`, which are also coverage and documentation |
| "Every command is tested" | review discipline | `cargo triad check --strict` |
| HTTP routes and error mapping | axum handlers per command, a hand-written error enum → status table | `Api::new(rt).aggregate::<A>()`; status and hint come from the declaration |
| OpenAPI | utoipa annotations, kept in sync by hand | generated from the model |
| Schema evolution of stored events | careful code review | upcasters, and `check --against triad.model.json` |
| Projections, process managers, timers, outbox | assembled per project | in `triad-runtime` ([patterns](docs/patterns.md)) |
| An agent that understands the domain | grep and hope | `describe --json`, `cargo triad mcp`, a gate that names what is missing |

Coming from cqrs-es, Encore, Axon or Marten? [docs/coming-from.md](docs/coming-from.md) maps the vocabulary, and [docs/cqrs-comparison.md](docs/cqrs-comparison.md) compares the read side honestly.

### What it is not

- **Not an ORM** and not a general web framework. It covers the write model and its contract; use sqlx and axum directly for everything else.
- **Not an identity system.** Authentication is a hook (`AggregateRoute::authorize`); the default actor and tenant headers are not authenticated.
- **Not infrastructure-from-code.** The Docker and AWS examples are hand-written (and not yet run; see below).
- **Not a message broker.** There is a transactional outbox and a reference SQS relay; a broker abstraction is planned.

## Built for humans and AI agents

An agent should not have to reconstruct a domain from handlers, migrations and tests. In triad-rs it can ask: `describe --json` returns the whole model, `query uncovered_commands` returns the to-do list, and `check --json --strict` says exactly what is missing, with a stub to paste. `cargo triad mcp` serves the same answers as MCP tools. Every new project ships `AGENTS.md`, `CLAUDE.md` and the triad skills.

With Claude Code, install the plugin (8 skills, 7 slash commands such as `/triad-rs:new` and `/triad-rs:scenario`):

```text
/plugin marketplace add justhamade/triad-rs
```

See [docs/ai-agent-guide.md](docs/ai-agent-guide.md) and [docs/skills.md](docs/skills.md).

## Performance

We measured one small HTTP + Postgres service (health check, create a task, read a task) on triad-rs and on hand-written Go, Fastify, Express and FastAPI servers. All five ran on the same machine against the same Postgres.

Requests per second at 64 concurrent connections:

| | Health check | Read a task | Create a task | Memory |
|---|---|---|---|---|
| **triad-rs** | 186k | 18.2k | 2.2k | 23 MiB |
| Go (net/http + pgx) | 97k | 32.6k | 12.5k | 29 MiB |
| Fastify | 93k | 21.2k | 10.1k | 242 MiB |
| Express | 20k | 8.7k | 6.6k | 325 MiB |
| FastAPI | 20k | 7.2k | 7.1k | 154 MiB |

- **The HTTP stack is fast and light.** The health check doesn't touch the runtime: it shows that axum under triad-rs is not the bottleneck. triad-rs uses the least memory.
- **Reads** are close to Fastify and about 40% below Go.
- **Writes are the cost of the guarantees.** A triad-rs create:
  - checks the result against the declaration;
  - writes three rows (state, global log, outbox) instead of one.

  These create numbers were measured while a global lock (`LOG_LOCK`) kept commits one at a time, about 2,400 per second on this machine. That lock has been removed: a reader waits at a gap and skips it only when Postgres can prove the position is empty ([ADR 0002](docs/adr/0002-ordered-log-without-a-global-lock.md)). This table has not been re-measured since, so the 2.2k figure is the old run, not a new result.

These numbers come from one run on a shared 4-vCPU cloud VM with untuned Postgres. Compare the rows with each other, not with other machines. The detailed report has the method, all three concurrency levels, latency, CPU and the caveats: [bench/README.md](bench/README.md). The benchmark code and raw results are in [justhamade/triad-rs-bench](https://github.com/justhamade/triad-rs-bench).

## Status and limits

| | |
|---|---|
| **Works today** | The core, scenarios and the gate; the CLI and `cargo triad` (`new`, `add`, `dev`, `doctor`, `describe`, `check`, `query`, `mcp`); the runtime (concurrency, idempotency keys, upcasting, projections, policies, timers, state cache, tracing); `MemoryStore` and `PostgresStore`; HTTP with OpenAPI and the dev dashboard; a server-rendered web UI (`triad-rs-web`); local AWS emulation (verified manually) |
| **Written, not yet run** | The Docker image and Compose stack, and the AWS Terraform (validated statically; never built or applied) |
| **Planned** | `#[derive(Model)]` for the whole declaration, property tests, deterministic simulation, persistent snapshots, declared projections and queries, a broker abstraction, generated IaC |

The API is 0.x and will change; [upgrading.md](docs/upgrading.md) lists every break. [status.md](docs/status.md) is the source of truth, row by row.

## Documentation

- **Learn:** [quickstart](docs/quickstart.md) · [tutorial](docs/tutorial.md) · [concepts](docs/concepts.md) · [coming from another framework](docs/coming-from.md)
- **Design a model:** [discovery](docs/discovery.md) (from a vague idea) · [migration](docs/migration.md) (from an existing service) · [patterns](docs/patterns.md)
- **Reference:** [CLI](docs/cli.md) · [testing](docs/testing.md) · [infrastructure](docs/infra.md) · [FAQ](docs/faq.md) · [all docs](docs/README.md)
- **Examples:** [`bank`](examples/bank) (event-sourced, invariants) · [`ledger`](examples/ledger) (state-stored, derives) · [`dunning`](examples/dunning) (projection, policy, timer) · [`tasks`](examples/tasks) + [`tasks-server`](examples/tasks-server) (the tutorial) · [`bank-server`](examples/bank-server/README.md) (Postgres, SQS, S3)

| Crate | Imported as | What |
|---|---|---|
| `triad-rs-core` | `triad_core` | The pure core: `Aggregate`, `Spec`, `App`, the catalog, the gate, OpenAPI and Mermaid output, the derives |
| `triad-rs-runtime` | `triad_runtime` | Runs commands against a `Store`; projections, policies, timers |
| `triad-rs-store-postgres` | `triad_store_postgres` | PostgreSQL store: events, state rows, global log, outbox |
| `triad-rs-http` | `triad_http` | axum routes, problem+json, `/openapi.json`, the dev dashboard |
| `triad-rs-cli` | `triad_cli` | The per-app `triad` binary: `describe`, `check`, `query`, `mcp` |
| `cargo-triad` | — | `cargo triad`: scaffolding and the dev loop |

The crates are published as `triad-rs-*` because `triad-core` on crates.io is an unrelated project ([why](docs/publishing.md#crate-names)).

## Contributing

Clone, then run `scripts/check.sh` (it must print `ALL CHECKS PASSED`). [CONTRIBUTING.md](CONTRIBUTING.md) has the rules. The design history is in [design/](design/README.md).

triad-rs is a sibling of [TriadJS](https://github.com/justhamade/triadjs): the same "one model, many outputs" idea, for domain models in Rust instead of HTTP APIs in TypeScript.

## License

MIT. Copyright (c) 2026 Justin Hamade; see [LICENSE](LICENSE).
