# AGENTS.md — working in this repo

triad-rs: a Rust domain model (pure `decide`/`evolve` aggregates, declarations, scenarios) that is
also the test suite, the coverage gate and a JSON catalog. Full guide: `docs/ai-agent-guide.md`.
What exists vs what is planned: `docs/status.md` (do not call planned features).

Principles, in order. The decision-rule form is [docs/ai-agent-guide.md](docs/ai-agent-guide.md#principles). The short form is [README.md](README.md#principles).

1. Keep context close and simple.
2. Performance: keep the hot path cheap, and measure it.
3. Event sourcing when you want it, not when you don't.
4. Security by default.
5. Flexibility and escape hatches.
6. Easy local dev and CI/CD.
7. One source of truth.
8. AI-first and predictable.
9. Behavior-driven and testable.
10. Server-rendered, minimal client code.
11. Domain language first.
12. The compiler catches it.
13. Observable by default.

When two of these conflict, prefer the one that keeps the feature easy to reason about, without weakening security or the compiler's guarantees. Performance comes next. Escape hatches exist so the happy path can stay strict.

This file is for working **inside the triad-rs repository**. To build an app, follow
`docs/quickstart.md`. `cargo install cargo-triad` installs 0.1.0. That release's `new` writes a
git dependency on this private repository and rejects `--version`. A binary built from this tree
pins `=0.2.0` unless you pass `--version 0.1.0`. Starting from a vague idea: `docs/discovery.md`.
Moving an existing service over: `docs/migration.md`. Every `cargo triad` command below works from
a clone too; with several apps choose one with `-p`, or run every app with
`cargo triad --workspace` (or `cargo run -q -p bank-triad -- <command>` without installing).

Run these before you say you are done (one command: `scripts/check.sh`):

    cargo fmt --all --check
    cargo clippy --workspace --all-targets --locked -- -D warnings
    cargo test --workspace --locked

`scripts/check.sh` passes `--locked` and still runs the domain-purity denylist. The supply-chain policy is separate: `cargo deny --locked check` (`deny.toml`). See CONTRIBUTING.md.

Ask the model, don't grep for it (the per-app binary lives in its own crate):

    cargo triad -p bank-triad describe --json --no-schemas      # whole model, small
    cargo triad -p bank-triad describe --json --aggregate Account
    cargo triad -p bank-triad query uncovered_commands           # your to-do list
    cargo triad -p bank-triad query scenarios_for Account.Withdraw
    cargo triad -p bank-triad check --json --strict

Rules (the gate enforces most of them):

1. Domain crates stay synchronous: no tokio/async/IO crates. `decide` and `evolve` are pure.
2. Every command needs at least one scenario. Adding a command variant means: add it to
   `declaration()`, add a scenario. `check` tells you exactly what is missing.
3. Declare what each command may `emits` and `errors`; undeclared behaviour fails.
4. Commands and events are enums using serde's default external tagging; variant names are the
   serde wire names. No `#[serde(tag = ..)]`, `untagged`, `flatten`, `#[serde(skip)]` /
   `skip_serializing` / `other`, or `#[schemars(skip)]` on them (skipped variants are invisible
   to the M0 gate).
5. Error codes look like `account.not_open` and are unique per application.
6. Start scenarios with `Self::scenario("name")` (not `Scenario::new`) inside `impl Spec`.
   Helper functions that build scenarios need `#[track_caller]`.
7. Never edit a committed `triad.model.json` by hand; regenerate with
   `TRIAD_UPDATE=1 cargo test -p bank --test snapshot` (same for `-p ledger`). The committed file is location-free but includes schemas.
8. Every scenario step needs an outcome: `then_events`, `then_no_events` or `then_error`
   (`then_state*` is an extra check, not an outcome). Rename `TODO…` stub scenarios.
   Put `.at(now_ms)` / `.as_actor(..)` *before* the `when` they apply to (they carry forward).
9. `evolve` must be total (use saturating/checked arithmetic); a panic in user code is reported as
   a failed scenario, not a crash, but it is still a bug.
10. `check` exits 0 = pass, 1 = failed gate, 2 = usage error. `--strict` turns warnings into errors.
11. Async / IO code (runtime, stores, HTTP, servers) lives only in crates marked
    `[package.metadata.triad] role = "adapter"`; unmarked crates are treated as pure domain
    crates by the denylist.
12. Never run `terraform apply`/`destroy` of `examples/aws-deploy/terraform`, `envs/dev`,
    `envs/prod` or `envs/bootstrap`, real-AWS `aws` commands, or `docker push` unless a human asked
    for exactly that. Applying `examples/aws-deploy/envs/local` to MiniStack is the emulator path:
    its provider only accepts a local endpoint and the dummy key `test`. `terraform fmt`,
    `init -backend=false` and `validate` need no credentials. The GitHub workflow
    `.github/workflows/aws-plan.yml` only plans. Use the `awsl` helper from
    `examples/local-ministack/env.sh`, never bare `aws`, against MiniStack.
13. If you change docs or examples, also run `scripts/check-docs.sh` (links, documented CLI output,
    plugin frontmatter, compose/hadolint/terraform when installed).
14. A web UI uses `triad-rs-web` (docs/web.md): forms send commands, never JSON; templates format
    values through domain types, never arithmetic; keep `WebApp::assert_forms()` in a test.
15. A new triad-rs migration follows [CONTRIBUTING.md](CONTRIBUTING.md#adding-a-triad-rs-migration): a new file, forward only, safe while the previous release is still running, and never an event payload change.
16. Every commit message follows Conventional Commits ([CONTRIBUTING.md](CONTRIBUTING.md#commit-messages)):
    `<type>(<scope>): <summary>`, for example `feat(examples): add the Pawtrace back office`.
    The type is one of `feat fix docs style refactor perf test build ci chore revert`, the summary
    starts in lower case, and the header is at most 100 characters. CI lints **every commit in a
    pull request**, not only its title, so fixing a message later means rewriting the branch.
    Check before you push: `npx --yes commitlint --from origin/main --to HEAD`.
17. Open pull requests against `main`. A stacked pull request is retargeted with
    `gh pr edit <n> --base main` as soon as its parent merges. Merging into a parent
    branch that is already merged drops the commits (see #47 and #50). The order,
    squash add/add conflicts, and the conflict checklist are in [docs/merging.md](docs/merging.md).

Map of the repo:

    crates/triad-core            package triad-rs-core (`use triad_core`): Aggregate, Spec, App, Catalog, check
    crates/triad-cli             package triad-rs-cli (`use triad_cli`): per-app CLI library (describe / check / query)
    crates/cargo-triad           the installable `cargo triad` tool: new, doctor, passthrough; templates are
                                 synced from plugin/skills (scripts/sync-cargo-triad-templates.sh)
    crates/triad-runtime         package triad-rs-runtime: async Runtime + Store port + MemoryStore (adapter)
    crates/triad-store-postgres  package triad-rs-store-postgres: PostgresStore, migrations, outbox (adapter)
    crates/triad-http            package triad-rs-http: axum routes, problem+json                  (adapter)
    crates/triad-web             package triad-rs-web: Maud views, forms as commands, live SSE      (adapter)
    examples/bank, ledger, tasks domain crates (tasks = docs/tutorial.md)
    examples/*-triad             their CLI binaries
    examples/bank-server         reference service (Postgres, SQS relay, S3)      (adapter)
    examples/bank-web            live account page with triad-rs-web (docs/web.md) (adapter)
    examples/tasks-server        tutorial HTTP server                              (adapter)
    examples/local-ministack     S3/SQS emulation scripts + smoke test
    examples/docker              Dockerfile + compose (app, postgres, ministack)
    examples/aws-deploy          Terraform: ECS Fargate, RDS, ALB, SQS, S3
    plugin/                      Claude Code skills + commands (docs/skills.md)
