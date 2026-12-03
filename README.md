# triad-rs

**Write your domain model once, as ordinary Rust. It becomes the spec, the test suite, the docs and the AI's context.**

> **Status: pre-release prototype.** There are no published crates and no stable API, and authentication is not built. [docs/status.md](docs/status.md) lists exactly what **works today**, what is **written, not yet run**, and what is **planned**. Every page in this repository uses those labels.

```rust
impl Aggregate for Task {
    fn decide(&self, command: &TaskCommand, ctx: &Ctx) -> Result<Vec<TaskEvent>, TaskError> { /* pure */ }
    fn evolve(&mut self, event: &TaskEvent) { /* total */ }
    fn declaration() -> Declaration { /* commands, what they emit, which errors, HTTP status + hint */ }
}

impl Spec for Task {
    fn scenarios() -> Vec<Scenario<Self>> {
        vec![Self::scenario("Completing twice is rejected")
            .given([created("Buy milk"), TaskEvent::Completed { at_ms: 1 }])
            .when(TaskCommand::Complete)
            .then_error("task.already_done")]
    }
}
```

From that one model you get:

| Output | How | Status |
|---|---|---|
| **Tests**: every scenario runs | `triad_core::assert_passes(&app())` | works today |
| **A coverage gate**: no command, error or event without a scenario, with stubs to paste | `cargo triad check --strict` | works today |
| **A catalog** for humans and agents (JSON, schemas, sliced queries) | `describe --json`, `query …` | works today |
| **An HTTP service** with problem+json errors that use your declared statuses and hints | `triad-http` + `triad-runtime` | works today |
| **Persistence**: in-memory or Postgres, event-sourced or state-stored, with an outbox | `triad-store-postgres` | works today |
| Local AWS (Ministack) | `examples/local-ministack` | works today (smoke verified manually) |
| Docker image, AWS Terraform | `examples/docker`, `examples/aws-deploy` | **written, not yet run** (validated only) |
| `#[derive(Model)]`, property tests, simulation, OpenAPI, `triad dev`, MCP | — | planned |

## Install and first run

triad-rs is a framework: you **install the tooling once** and **depend on the crates**, you do not clone it. The tooling is `cargo-triad`, a Cargo subcommand (the same pattern as `cargo nextest` or `sqlx-cli`).

```sh
# 1. Prerequisites: Rust stable via https://rustup.rs (MSRV 1.85)
# 2. Install the tool (works today). The repository is private, so Git needs your credentials:
gh auth setup-git                      # once; or: export CARGO_NET_GIT_FETCH_WITH_CLI=true
cargo install --git https://github.com/justhamade/triad-rs cargo-triad
#    after the crates are published (planned, docs/publishing.md):  cargo install cargo-triad

# 3. Create a project and use the tooling
cargo triad new my-app && cd my-app
cargo triad check          # 6 scenarios, 0 failed, PASS
cargo triad describe       # the model, for humans (add --json for tools)
cargo triad query uncovered_commands    # [] when every command has a scenario
```

Until the `docs-examples` branch is merged to `main`, add `--branch docs-examples` to the `cargo install` and `cargo triad new` commands. These commands were run and their output is in the [quickstart](docs/quickstart.md#1-install). The next step there is adding a command and a scenario and watching the gate fail, then pass.

## Start here

1. **[Quickstart](docs/quickstart.md)** (10 min): install, create a project, run the gate, add a command. Needs only Rust.
2. **[Tutorial](docs/tutorial.md)** (45 min): build `Task` from an empty crate to HTTP + Postgres. Every step was run, and the result is committed in `examples/tasks*`.
3. **[Discovery](docs/discovery.md)**: from a vague idea to a first model (event storming lite, glossary, aggregates, first scenarios).
4. **[Migration](docs/migration.md)**: bring an existing service over one bounded context at a time.
5. **[Concepts](docs/concepts.md)**: aggregates, declarations, scenarios, the gate, the catalog, the runtime.

Requirements:

- Rust stable (edition 2024). MSRV is 1.85 for the core; `bank-server` needs 1.88 because of the AWS SDK.
- Git access to this private repository, until it is public.

Contributing, or running the bundled examples from a clone? See [CONTRIBUTING.md](CONTRIBUTING.md): `git clone`, then `scripts/check.sh`.

## Run it anywhere

| Where | Guide | Verified |
|---|---|---|
| Laptop, in memory | [examples/bank-server](examples/bank-server/README.md) | yes |
| Laptop + Postgres | [docs/infra.md](docs/infra.md#postgresql) | yes, manually (PostgreSQL 17); CI job added, not yet run on GitHub |
| Laptop + Ministack (S3, SQS) | [examples/local-ministack](examples/local-ministack/README.md) | yes, manually (smoke test); CI job added, not yet run on GitHub |
| Docker Compose (app + Postgres + Ministack) | [examples/docker](examples/docker/README.md) | **written, not yet run** (config and hadolint only) |
| AWS (ECS Fargate, private RDS, ALB, SQS, S3) | [examples/aws-deploy](examples/aws-deploy/README.md) | **written, not yet run** (`terraform validate` and trivy only; never applied) |

## Working with AI agents

triad-rs is designed so that a coding agent can ask the model questions instead of grepping the code. The gate tells the agent exactly what is missing.

- [`AGENTS.md`](AGENTS.md) and [`CLAUDE.md`](CLAUDE.md) are read automatically.
- [docs/ai-agent-guide.md](docs/ai-agent-guide.md) is the full guide.
- [docs/skills.md](docs/skills.md) describes the **Claude Code plugin**: 8 skills and 7 slash commands. Install it with `/plugin marketplace add justhamade/triad-rs`.

## Repository map

| Path | What |
|---|---|
| `crates/triad-core` (`triad-rs-core`) | The pure core: `Aggregate`, `Spec`, `App`, `Catalog`, `check` |
| `crates/triad-cli` (`triad-rs-cli`) | Per-app CLI library (`describe`, `check`, `query`) |
| `crates/cargo-triad` | The installable `cargo triad` tool: `new`, `doctor`, and passthrough to the app's CLI |
| `crates/triad-runtime`, `triad-store-postgres`, `triad-http` (`triad-rs-runtime`, `triad-rs-store-postgres`, `triad-rs-http`) | Adapters: async runtime, stores, axum routes |
| `examples/` | `bank`, `ledger`, `tasks` (domains); `*-triad` (CLIs); `bank-server`, `tasks-server`; `local-ministack`, `docker`, `aws-deploy` |
| `plugin/`, `.claude-plugin/` | Claude Code plugin and marketplace |
| `docs/` | Guides ([index](docs/README.md)), [DESIGN.md](docs/DESIGN.md), [REVIEW-LOG.md](docs/REVIEW-LOG.md) |
| `scripts/check.sh`, `scripts/check-docs.sh` | The CI gates |

## Relationship to TriadJS

triad-rs is a sibling of [TriadJS](https://github.com/justhamade/triadjs), not a port. They share the "one model, many outputs" idea and aim to share a catalog format. See [DESIGN.md §6](docs/DESIGN.md).

## License

MIT. The same license as the sibling [TriadJS](https://github.com/justhamade/triadjs) project. Copyright (c) 2026 Justin Hamade; see [LICENSE](LICENSE).
