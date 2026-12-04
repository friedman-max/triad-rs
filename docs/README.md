# triad-rs documentation

Each page marks every feature as **works today**, **written, not yet run**, or **planned**. The single source for those labels is [status.md](status.md).

## Learn

| Page | For | Time |
|---|---|---|
| [quickstart.md](quickstart.md) | Install `cargo-triad`, create a project, run the gate, add a command | 10 min |
| [tutorial.md](tutorial.md) | Build a `Task` aggregate from an empty crate to HTTP + Postgres | 45 min |
| [discovery.md](discovery.md) | From a vague idea to a first model: event storming lite, glossary, aggregates, first scenarios | 30 min |
| [migration.md](migration.md) | Bring an existing service over one bounded context at a time | 20 min |
| [concepts.md](concepts.md) | What aggregates, declarations, scenarios, the gate, the catalog and the runtime are | 15 min |
| [coming-from.md](coming-from.md) | The same ideas under the names cqrs-es, Encore, Axon, Marten and Decider users know | 10 min |

## Reference

| Page | Covers |
|---|---|
| [cli.md](cli.md) | `cargo triad new`/`add`/`dev`/`doctor`, `describe` (also OpenAPI and Mermaid), `check`, `query`, `mcp`; exit codes; violation kinds. The output shown is CI-checked |
| [testing.md](testing.md) | Scenarios, invariants, snapshots, runtime/HTTP/Postgres tests, the Ministack smoke test |
| [patterns.md](patterns.md) | Several apps, event upcasting, commands that need outside data, projections, process managers, idempotency, auth hooks |
| [cqrs-comparison.md](cqrs-comparison.md) | Read models, sagas, outbox and upcasting next to Marten, Wolverine and Axon: what exists, proposed APIs, roadmap |
| [web.md](web.md) | Server-rendered UI with triad-rs-web: views, forms that send commands, live pages, the form check, security |
| [infra.md](infra.md) | Env contract; Postgres, outbox, Ministack, Docker, AWS; security checklist |
| [faq.md](faq.md) | Common errors and their fixes |
| [status.md](status.md) | Works today, written-not-yet-run, and planned |
| [../design/](../design/README.md) | Design history: DESIGN.md (milestones), the review log, research |
| [publishing.md](publishing.md) | crates.io: 0.1.0 is published; further releases, names, the dry-run workflow |
| [upgrading.md](upgrading.md) | Breaking changes from 0.1.0 to 0.2.0, and how to move a database |
| [../CONTRIBUTING.md](../CONTRIBUTING.md) | Working on triad-rs itself: clone, `scripts/check.sh`, the rules |

## AI agents

| Page | Covers |
|---|---|
| [ai-agent-guide.md](ai-agent-guide.md) | The full guide for coding agents: orientation, loop, rules, recipes |
| [skills.md](skills.md) | The Claude Code plugin: skills, slash commands, installation |
| [../AGENTS.md](../AGENTS.md), [../CLAUDE.md](../CLAUDE.md) | Short versions read automatically by agents |

## Examples

| Example | What it shows | Verified |
|---|---|---|
| [bank](../examples/bank) | Event-sourced aggregate, 12 scenarios, invariants | `cargo test` |
| [ledger](../examples/ledger) | State-stored aggregate | `cargo test` |
| [dunning](../examples/dunning) | Projection, policy dispatch and a trial-end timer | `cargo test` |
| [tasks](../examples/tasks) + [tasks-server](../examples/tasks-server) | The tutorial's result | `cargo test`, manual curl run, PG 17 |
| [bank-web](../examples/bank-web/README.md) | Live account page with triad-rs-web: forms as commands, `bank::Money` formatting | tests, Chromium smoke (manual) |
| [bank-server](../examples/bank-server/README.md) | Reference service: Postgres, SQS outbox relay, S3 export, health checks | tests, Ministack smoke, PG 17 |
| [local-ministack](../examples/local-ministack/README.md) | S3 + SQS emulation scripts | smoke test passed |
| [docker](../examples/docker/README.md) | Static distroless image, Compose with Postgres + Ministack | config and hadolint only |
| [aws-deploy](../examples/aws-deploy/README.md) | Terraform: ECS Fargate, private RDS, ALB, SQS, S3, scoped IAM | `validate` and trivy only; never applied |

## Design

[DESIGN.md](../design/DESIGN.md) holds the full design, the milestones and the decisions. [REVIEW-LOG.md](../design/REVIEW-LOG.md) lists the review findings and how each was handled. Background research is in [research/](../design/research/). Architecture decision records are in [adr/](adr/): [0001](adr/0001-web-adapter-axum-maud-datastar.md) builds the UI on the server (Axum + Maud + Datastar); the result is [web.md](web.md). [0002](adr/0002-ordered-log-without-a-global-lock.md) keeps the event log in order without a global lock. [0003](adr/0003-the-read-side.md) proposes declared projections, a projection runner and declared queries. [0004](adr/0004-migrations.md) sets who migrates what: triad-rs's tables, your tables, projection tables, and why stored events are never rewritten.
