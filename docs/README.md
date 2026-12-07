# triad-rs documentation

Read in this order when you are new. Each page says whether a feature works today, is written but not yet run, or is planned. Those labels are defined in [status.md](status.md).

crates.io has 0.1.0. This repository is 0.2.0 and is not published. `new`, `doctor`, `describe`, `check` and `query` are in 0.1.0. `add`, `dev`, `new --with`, `describe --openapi`, `describe --mermaid`, `check --against`, `mcp`, declared projections and declared queries are **unreleased (0.2.0)**: on `main`, not on crates.io. `Lifecycle::Inline` is not available. The [quickstart](quickstart.md) is the path that builds from crates.io. Commands that exist only in this tree are [unreleased.md](unreleased.md).

## Getting started

| Page | For | Time |
|---|---|---|
| [quickstart.md](quickstart.md) | Install `cargo-triad`, create a project that builds from crates.io, run the gate, add a command | 10 min |
| [unreleased.md](unreleased.md) | What is on `main` and not on crates.io, and how to install it from git | 5 min |
| [tutorial.md](tutorial.md) | Build a `Task` aggregate by hand, then HTTP and Postgres | 45 min |

## Concepts

| Page | For | Time |
|---|---|---|
| [concepts.md](concepts.md) | Aggregates, declarations, scenarios, the gate, the catalog, the runtime | 15 min |
| [ai-agent-guide.md](ai-agent-guide.md#principles) | The thirteen principles, as decision rules | 10 min |
| [coming-from.md](coming-from.md) | The same ideas under the names used by cqrs-es, Encore, Axon, Marten and Decider | 10 min |
| [cqrs-comparison.md](cqrs-comparison.md) | Read models, sagas, outbox and upcasting next to Marten, Wolverine and Axon. Section 3 is design, not code | 15 min |

## Guides

| Page | For |
|---|---|
| [discovery.md](discovery.md) | From a vague idea to a first model: event storming lite, glossary, aggregates, first scenarios |
| [migration.md](migration.md) | An existing service, one bounded context at a time |
| [patterns.md](patterns.md) | The code for several apps, upcasting, projections, policies, timers, idempotency, auth |
| [testing.md](testing.md) | Scenarios, invariants, snapshots, runtime, HTTP and Postgres tests |
| [web.md](web.md) | Server-rendered UI: views, forms that send commands, live pages |
| [ai-agent-guide.md](ai-agent-guide.md) | How a coding agent should work in this repository |
| [skills.md](skills.md) | The Claude Code plugin: skills and slash commands |

Discovery chooses the model. Patterns is how you implement the pieces after that. The quickstart scaffolds a project. The tutorial rebuilds one aggregate so you can see each piece.

## Reference

| Page | Covers |
|---|---|
| [cli.md](cli.md) | `cargo triad` commands. The output blocks are re-run in CI against this repository's binary |
| [faq.md](faq.md) | Common errors and the fix |
| [status.md](status.md) | Works today, written but not yet run, planned |
| [upgrading.md](upgrading.md) | Breaking changes from 0.1.0 to this tree, including the database |

## Operations

| Page | Covers |
|---|---|
| [infra.md](infra.md) | Environment variables, Postgres, the outbox, Ministack, Docker, AWS, the security checklist |
| [publishing.md](publishing.md) | crates.io names and how a release is cut. Agents do not publish |

## Examples

| Example | What it shows | How it is checked |
|---|---|---|
| [bank](../examples/bank) | Event-sourced aggregate, invariants | `cargo test` |
| [ledger](../examples/ledger) | State-stored aggregate, the derives | `cargo test` |
| [dunning](../examples/dunning) | Projection, policy and a timer | `cargo test` |
| [tasks](../examples/tasks) + [tasks-server](../examples/tasks-server) | The tutorial's result | `cargo test`, a manual HTTP run, Postgres 17 |
| [bank-web](../examples/bank-web/README.md) | The web adapter (`triad-rs-web`): a live account page whose forms are commands, and a live query | tests, plus a Playwright suite in headless Chromium (CI job `bank-web-e2e`) |
| [Pawtrace](../demo/pawtrace/README.md) | A pet shop and back office built with `triad-rs-web` and gallery components | tests, plus a Playwright and axe suite run by hand |
| [bank-server](../examples/bank-server/README.md) | Postgres, SQS relay, S3 export, health checks | tests, Ministack smoke, Postgres 17 |
| [local-ministack](../examples/local-ministack/README.md) | S3 and SQS on localhost | smoke test, run by hand |
| [docker](../examples/docker/README.md) | Image and Compose | config and hadolint only. Never started |
| [aws-deploy](../examples/aws-deploy/README.md) | Terraform for ECS, RDS, ALB, SQS, S3 | `terraform validate` only. Never applied |

## Design history

[DESIGN.md](../design/DESIGN.md) is the design, the milestones and the decisions. [REVIEW-LOG.md](../design/REVIEW-LOG.md) is how review findings were handled. Background notes are in [research/](../design/research/).

Architecture decision records in [adr/](adr/):

- [0001](adr/0001-web-adapter-axum-maud-datastar.md) builds the UI on the server. The result is [web.md](web.md), and it works today.
- [0002](adr/0002-ordered-log-without-a-global-lock.md) is accepted and built. Writers do not take a global log lock. The write benchmark has not been re-run ([bench/README.md](../bench/README.md)).
- [0003](adr/0003-the-read-side.md) records declared projections, the runner and declared queries. Those are in this repository and unreleased (0.2.0). `Lifecycle::Inline` is refused. Live queries are built (`QueryDecl::live`). See [patterns.md](patterns.md).
- [0004](adr/0004-migrations.md) sets who migrates what: triad-rs's tables, your tables, projection tables, and why stored events are never rewritten.
- [0005](adr/0005-self-contained-ddd-blocks.md) is accepted and built: self-contained blocks for aggregates, commands, events, projections, queries and processes. The long samples are in [design/adr-0005-blocks.md](../design/adr-0005-blocks.md). Ledger, tasks and dunning stay on the legacy trait through 0.3.
- [0006](adr/0006-one-dev-explorer.md) is **proposed**: keep one dev explorer (`/_triad` or `/_triad/x`) or both. The options are written down; the owner decides.

[CONTRIBUTING.md](../CONTRIBUTING.md) is how to work on triad-rs itself. [AGENTS.md](../AGENTS.md) and [CLAUDE.md](../CLAUDE.md) are the short files agents read.
