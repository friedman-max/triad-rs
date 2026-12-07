# triad-rs

[![triad-rs-core on crates.io](https://img.shields.io/crates/v/triad-rs-core.svg)](https://crates.io/crates/triad-rs-core)
[![cargo-triad on crates.io](https://img.shields.io/crates/v/cargo-triad.svg)](https://crates.io/crates/cargo-triad)
[![docs.rs](https://img.shields.io/docsrs/triad-rs-core.svg)](https://docs.rs/triad-rs-core)

**Write the domain once. The rules, the tests and the catalog are that same code.**

`decide` turns a command into events or a coded error. `evolve` folds events into state. Scenarios are the tests, and `cargo triad check --strict` fails when a command, event or error has none. People and agents read one model.

crates.io has **0.1.0**. This repository is **0.2.0** and is not published. MSRV 1.85. [status.md](docs/status.md) is the row-by-row list.

## Principles

The same list, written as decision rules, is in [the agent guide](docs/ai-agent-guide.md#principles).

1. **Keep context close and simple.** Everything about a feature lives in one place, so it is easy to read and reason about. A command's types, rule, route, errors and scenarios sit together.
2. **Performance.** Stay fast under load. Choose designs that keep the hot path cheap, and measure them.
3. **Event sourcing when you want it, not when you don't.** Event sourcing is available, not required. Persist current state instead, without rewriting the domain.
4. **Security.** Secure by default. Callers are authorized and scoped, secrets stay out of the codebase, and the supply chain is audited.
5. **Flexibility and escape hatches.** The happy path is opinionated. Step off it when a block does not fit.
6. **Easy local dev and CI/CD.** Getting started and staying green is one command, locally and in CI.
7. **One source of truth.** The spec, validation, API description, tests and docs come from one definition, so they cannot drift apart.
8. **AI-first and predictable.** Fixed conventions and explicit types, so an agent or a new human can add a feature by following the pattern.
9. **Behavior-driven and testable.** Every command ships with its scenarios, and one test command runs them.
10. **Server-rendered, minimal client code.** The server builds the page. The browser shows HTML and a small amount of script.
11. **Domain language first.** Name code for the domain and for commands, events, queries, projections and processes, not for request plumbing.
12. **The compiler catches it.** Mistakes fail at build time, not in production.
13. **Observable by default.** You can see what the system is doing without bolting on a separate observability stack.

## Quickstart

Rust 1.85 or newer. No database and no clone. Run this outside any Cargo workspace.

```sh
cargo install cargo-triad
cargo triad new my-app
cd my-app
```

```text
cargo-triad 0.1.0
Created `my-app` in ./my-app (16 files; triad-core and triad-cli from git https://github.com/justhamade/triad-rs).
```

The published 0.1.0 tool writes a git dependency on this private repository and rejects `--version`. Replace the two lines in `my-app/Cargo.toml`:

```toml
triad-core = { package = "triad-rs-core", version = "=0.1.0" }
triad-cli = { package = "triad-rs-cli", version = "=0.1.0" }
```

Do not `cargo add triad-core`. That name is a different crate.

```sh
cargo triad check
```

```text
6 scenarios, 0 failed, PASS
```

`cargo triad describe` prints the `Task` model. `cargo triad query uncovered_commands` prints `[]`. The longer walk (add a command, watch the gate fail, then pass) is the [quickstart](docs/quickstart.md). Commands that exist only in this repository (`add`, `dev`, `--with`, OpenAPI, `mcp`) are [unreleased](docs/unreleased.md).

On 0.1.0, `cargo triad add aggregate Invoice` exits 2. The first line of the output is:

```text
error: unknown command `add`
```

## A 30-second example

This is the API in this repository. CI compiles it from this file. A project from `cargo triad new` on crates.io uses the same idea with names written as strings. `#[derive(Variants, DomainError)]` is not in the published crates.

```rust
use triad_core::prelude::*;

/// A counter that refuses to go above 100.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Counter {
    pub value: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema, Variants)]
pub enum CounterCommand {
    /// Add to the counter.
    Add { by: u32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema, Variants)]
pub enum CounterEvent {
    /// The counter went up.
    Added { by: u32 },
}

#[derive(Clone, Debug, PartialEq, thiserror::Error, Serialize, JsonSchema, DomainError)]
pub enum CounterError {
    #[error("over the limit")]
    #[triad(code = "counter.over_limit", http = 409, hint = "Add at most 100 in total.")]
    OverLimit,
}

impl Aggregate for Counter {
    const NAME: &'static str = "Counter";
    type Id = String;
    type Command = CounterCommand;
    type Event = CounterEvent;
    type Error = CounterError;

    fn initial() -> Self {
        Self::default()
    }

    fn decide(&self, command: &CounterCommand, _: &Ctx) -> Result<Vec<CounterEvent>, CounterError> {
        match command {
            CounterCommand::Add { by } if self.value.saturating_add(*by) > 100 => {
                Err(CounterError::OverLimit)
            }
            CounterCommand::Add { by } => Ok(vec![CounterEvent::Added { by: *by }]),
        }
    }

    fn evolve(&mut self, event: &CounterEvent) {
        if let CounterEvent::Added { by } = event {
            self.value = self.value.saturating_add(*by);
        }
    }

    fn declaration() -> Declaration {
        Declaration::new()
            .command(
                CommandDecl::new(CounterCommand::ADD)
                    .emits([CounterEvent::ADDED])
                    .errors([CounterError::OVER_LIMIT]),
            )
            .command_docs_of::<CounterCommand>()
            .events_of::<CounterEvent>()
            .errors_of::<CounterError>()
    }
}

impl Spec for Counter {
    fn scenarios() -> Vec<Scenario<Self>> {
        vec![
            Self::scenario("Adding raises the value")
                .when(CounterCommand::Add { by: 5 })
                .then_events([CounterEvent::Added { by: 5 }]),
            Self::scenario("Going over the limit is rejected")
                .given([CounterEvent::Added { by: 99 }])
                .when(CounterCommand::Add { by: 2 })
                .then_error(CounterError::OVER_LIMIT),
        ]
    }
}

fn app() -> App {
    App::new("counters").aggregate::<Counter>(Persistence::EventSourced)
}

triad_core::assert_passes(&app());
```

## What works today

| | This repository | crates.io 0.1.0 |
|---|---|---|
| Aggregates, scenarios, the gate, `describe` / `check` / `query` | yes | yes, after the pin edit above |
| HTTP routes and Postgres (events, state, outbox) | yes | yes |
| Derives, OpenAPI, web UI, `add` / `dev` / `--with`, projections and queries | yes, [unreleased](docs/unreleased.md) | no |

The full table is [status.md](docs/status.md). Coming from another framework: [coming-from.md](docs/coming-from.md).

## Documentation

[Index](docs/README.md).

| | |
|---|---|
| Getting started | [quickstart](docs/quickstart.md) · [tutorial](docs/tutorial.md) · [unreleased 0.2.0](docs/unreleased.md) |
| Concepts | [concepts](docs/concepts.md) · [coming from](docs/coming-from.md) · [CQRS](docs/cqrs-comparison.md) |
| Guides | [discovery](docs/discovery.md) · [migration](docs/migration.md) · [patterns](docs/patterns.md) · [testing](docs/testing.md) · [web](docs/web.md) |
| Reference | [CLI](docs/cli.md) · [FAQ](docs/faq.md) · [status](docs/status.md) · [upgrading](docs/upgrading.md) |
| Operations | [infrastructure](docs/infra.md) |
| Examples | [bank](examples/bank) · [bank-server](examples/bank-server/README.md) (HTTP, Postgres, SQS, S3) · [bank-web](examples/bank-web/README.md) (the web adapter `triad-rs-web`: forms as commands, a live balance) · [tasks](examples/tasks) (the tutorial) · [Pawtrace](demo/pawtrace/README.md) (a shop and back office in Maud and Datastar) · [all examples](docs/README.md#examples) |

## Performance

One comparison of a small HTTP and Postgres service, run on 2026-12-04. These create numbers were measured while a global lock (`LOG_LOCK`) kept commits one at a time, about 2,400 per second on this machine. That lock has been removed: a reader waits at a gap and skips it only when Postgres can prove the position is empty ([ADR 0002](docs/adr/0002-ordered-log-without-a-global-lock.md)). The table has not been re-measured since, so the 2.2k figure is the old run, not a new result. Method and numbers: [bench/README.md](bench/README.md). The code and raw results: [justhamade/triad-rs-bench](https://github.com/justhamade/triad-rs-bench).

## Contributing

`scripts/check.sh` must print `ALL CHECKS PASSED`. Doc changes also need `scripts/check-docs.sh`. The supply-chain gate is `cargo deny --locked check`. [CONTRIBUTING.md](CONTRIBUTING.md).

triad-rs is a sibling of [TriadJS](https://github.com/justhamade/triadjs): one model, many outputs, for domain models in Rust.

## License

MIT. Copyright (c) 2026 Justin Hamade. [LICENSE](LICENSE).
