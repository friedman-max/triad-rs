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

## Reference

| Page | Covers |
|---|---|
| [cli.md](cli.md) | `cargo triad new`/`doctor`, `describe`, `check`, `query`; exit codes; violation kinds. The output shown is CI-checked |
| [testing.md](testing.md) | Scenarios, invariants, snapshots, runtime/HTTP/Postgres tests, the Ministack smoke test |
| [patterns.md](patterns.md) | Several apps, event upcasting, projections, process managers, idempotency, auth hooks |
| [infra.md](infra.md) | Env contract; Postgres, outbox, Ministack, Docker, AWS; security checklist |
| [faq.md](faq.md) | Common errors and their fixes |
| [status.md](status.md) | Works today, written-not-yet-run, and planned |
| [publishing.md](publishing.md) | crates.io: 0.1.0 is published; further releases, names, the dry-run workflow |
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
| [tasks](../examples/tasks) + [tasks-server](../examples/tasks-server) | The tutorial's result | `cargo test`, manual curl run, PG 17 |
| [bank-server](../examples/bank-server/README.md) | Reference service: Postgres, SQS outbox relay, S3 export, health checks | tests, Ministack smoke, PG 17 |
| [local-ministack](../examples/local-ministack/README.md) | S3 + SQS emulation scripts | smoke test passed |
| [docker](../examples/docker/README.md) | Static distroless image, Compose with Postgres + Ministack | config and hadolint only |
| [aws-deploy](../examples/aws-deploy/README.md) | Terraform: ECS Fargate, private RDS, ALB, SQS, S3, scoped IAM | `validate` and trivy only; never applied |

## Design

[DESIGN.md](DESIGN.md) holds the full design, the milestones and the decisions. [REVIEW-LOG.md](REVIEW-LOG.md) lists the review findings and how each was handled. Background research is in [research/](research/).
