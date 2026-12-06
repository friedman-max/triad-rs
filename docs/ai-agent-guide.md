# AI agent guide

This page is written for **coding agents** (Claude Code, Codex, Cursor and others) and for the people who supervise them. It is self-contained: an agent can work from this page plus the repository. Short versions live in [`AGENTS.md`](../AGENTS.md) and [`CLAUDE.md`](../CLAUDE.md). For Claude Code, the plugin skills in [`plugin/`](../plugin) load the relevant parts on demand (see [skills.md](skills.md)).

Everything here **works today** unless it is marked planned. If a command on this page fails, report it instead of improvising around it.

## Principles

When two principles pull in different directions, prefer the one that keeps the feature easy to reason about, without weakening security or the compiler's guarantees. Performance comes next. Escape hatches exist so the happy path can stay strict.

The short list is also in [README.md](../README.md#principles). Statements stay free of library names. Where each one shows up today is at the end of this section.

1. **Keep context close and simple.** When in doubt, put a command's types, rule, route, errors and scenarios in one place. A feature that is spread across layers is harder for a person and for an agent to change safely.
2. **Performance.** When in doubt, keep the hot path cheap and measure it. Prefer work on the server, avoid a global bottleneck, and keep a budget for what each page costs the browser.
3. **Event sourcing when you want it, not when you don't.** When in doubt, keep the domain code the same and choose persistence when the aggregate is registered. Event sourcing is available. It is not required.
4. **Security.** When in doubt, refuse the request. Callers are authorized and scoped, secrets stay out of the codebase, and the supply chain is audited. Do not trade this away for a shorter demo.
5. **Flexibility and escape hatches.** When in doubt, keep the happy path strict and leave an escape hatch. Odd routes, the underlying HTTP stack, and pluggable stores stay available so the default does not have to cover every case.
6. **Easy local dev and CI/CD.** When in doubt, make the local command and the CI command the same. A new app should scaffold and gate quickly.
7. **One source of truth.** When in doubt, extend the declaration instead of writing a second description. The spec, validation, API description, tests and docs come from that one definition.
8. **AI-first and predictable.** When in doubt, follow the existing recipe. Fixed conventions and explicit types mean the gate can say exactly what is missing.
9. **Behavior-driven and testable.** When in doubt, add the scenario first. A command without one fails the gate. The same test command is what CI and agents run.
10. **Server-rendered, minimal client code.** When in doubt, build the page on the server. The browser displays HTML and a small amount of script. A new screen is a template, not a separate frontend app.
11. **Domain language first.** When in doubt, use the business's words and the command, event, query, projection and process names. Do not name a rule after the request library that delivers it.
12. **The compiler catches it.** When in doubt, make the mistake a type error. A renamed field or a new variant should fail the build everywhere it is used, including templates.
13. **Observable by default.** When in doubt, record what each command did from the first run. A developer should see the log, the projections and health without adding a second stack.

### Where this shows up today

1. **Context close and simple.** [ADR 0005](adr/0005-self-contained-ddd-blocks.md) and `triad_core::blocks`. `examples/bank` is written this way. The long samples are in [design/adr-0005-blocks.md](../design/adr-0005-blocks.md).
2. **Performance.** [ADR 0001](adr/0001-web-adapter-axum-maud-datastar.md) keeps the UI on the server. [ADR 0002](adr/0002-ordered-log-without-a-global-lock.md) keeps the log ordered without a global lock. The write benchmark has not been re-run since that lock was removed.
3. **Event sourcing optional.** `Persistence::EventSourced` and `Persistence::StateStored` on `App::aggregate`. The same `decide` and `evolve` run either way. `examples/ledger` and the tutorial are state-stored. `examples/bank` is event-sourced. Switching modes does not migrate existing data. Events still go to the log and the outbox in both modes. There is no mode that skips the log.
4. **Security.** Authorize and scope hooks on routes, queries and live queries. The web crate sets a content security policy. Secrets guidance is in [infra.md](infra.md). There is no built-in identity system (`x-actor` is unauthenticated). Supply-chain policy is `deny.toml`, `SECURITY.md` and `.github/workflows/supply-chain.yml` (issue #38).
5. **Flexibility.** `triad_http::endpoint` for health and other odd routes. `Api` is a router you can extend. `Store` is a port (`MemoryStore`, `PostgresStore`). Adapter crates are marked `[package.metadata.triad] role = "adapter"`. The legacy `Aggregate` trait remains for ledger, tasks and dunning through 0.3.
6. **Easy local dev and CI/CD.** `cargo triad new`, `doctor`, `dev`, and `check` (also `test`). Contributors and CI run `scripts/check.sh`. Docs use `scripts/check-docs.sh`. CI is `.github/workflows/check.yml`.
7. **One source of truth.** Declarations, the catalog, `cargo triad describe` (including OpenAPI and Mermaid), scenarios and the coverage gate.
8. **AI-first.** `AGENTS.md`, this guide, `cargo triad describe` / `query` / `check --json --strict`, and the Claude plugin under `plugin/`.
9. **Behavior-driven.** Every command needs at least one scenario. `cargo triad check` and `cargo triad test` run the same gate. The phrase table is in [design/adr-0005-blocks.md](../design/adr-0005-blocks.md).
10. **Server-rendered.** [ADR 0001](adr/0001-web-adapter-axum-maud-datastar.md) and [web.md](web.md). Forms are commands. Templates use domain types.
11. **Domain language.** Block and catalog names follow the domain. See [ADR 0005](adr/0005-self-contained-ddd-blocks.md) and [concepts.md](concepts.md).
12. **The compiler catches it.** Templates use domain types. `Variants` and `DomainError` derives name variants and error codes. Undeclared behaviour fails the gate and the runtime.
13. **Observable by default.** `triad.command` and `triad.projection` tracing spans. There is no metrics API. The dev dashboard at `/_triad` is opt-in (`Api::dev_dashboard()`). `bank-web` mounts it only in debug builds, `tasks-server` mounts it in every build, and `bank-server` mounts it when `TRIAD_DEV_DASHBOARD=1`.

**Setup.** This page is for a checkout of the repository. Inside the checkout, the commands below use `-p bank-triad` (or `cargo run -q -p bank-triad --`), which is this tree and does not need a crates.io install. To build an app without cloning, follow [quickstart.md](quickstart.md#1-install-and-create-a-project): `cargo install cargo-triad` is 0.1.0, and that release's `new` writes a git dependency you replace with `version = "=0.1.0"`. `add`, `dev`, `--with`, `describe --openapi` and `mcp` are unreleased (0.2.0). They need `cargo install --git https://github.com/justhamade/triad-rs cargo-triad` and libraries from the same git URL. A 0.1.0 pin cannot compile `add`. See [unreleased.md](unreleased.md). `cargo triad doctor` checks the toolchain and the wiring. A vague idea: [discovery.md](discovery.md). An existing service: [migration.md](migration.md).

## 1. Orient yourself (read these first, in order)

1. `examples/<app>/src/lib.rs`, the `app()` function. It is the whole registry: which aggregates exist and how each is persisted.
2. The model, without reading every file:

   ```sh
   cargo triad -p bank-triad describe --json --no-schemas          # ~14 KB, whole app
   cargo triad -p bank-triad describe --json --aggregate Account   # one aggregate with JSON Schemas
   ```

3. Your to-do list: `cargo triad -p bank-triad query uncovered_commands`. If it returns `[]`, every command has a scenario.
4. The existing style for a command: `cargo triad -p bank-triad query scenarios_for Account.Withdraw`.

Use the CLI rather than grep to answer questions about the model. It is cheaper in tokens and it is authoritative.

| Question | Command |
|---|---|
| Which aggregates, commands and events exist? | `query list_aggregates` |
| What may command X emit or return? | `describe --json --no-schemas --aggregate A`, then look at `commands[].emits` / `errors` |
| What does an error code mean, and which HTTP status does it map to? | `describe --json --no-schemas --aggregate A`, then look at `errors[]` (`code`, `http`, `hint`, `doc`) |
| What fields does a command have? | `describe --json --aggregate A`, then look at `schemas.command` |
| Which scenarios cover X? | `query scenarios_for A.X` |
| Is everything green? | `check --json --strict` (exit 0), then `scripts/check.sh` |

## 2. The loop

```text
edit enum / decide / evolve / declaration
        │
        ▼
cargo triad check --json --strict   ◀── repeat until exit 0   (-p <app>-triad in a workspace)
        │   (violations carry a `stub` to paste, with source lines)
        ▼
TRIAD_UPDATE=1 cargo test -p <app> --test snapshot     (only if the model changed on purpose)
        │
        ▼
scripts/check.sh   →  "ALL CHECKS PASSED"               (fmt, clippy -D warnings, tests, denylist)
```

Do not say you are done until `scripts/check.sh` prints `ALL CHECKS PASSED` **and** exits 0. Check the exit code; do not rely only on grepping the output.

## 3. Rules (the gate enforces most of them)

1. **Domain crates are pure and synchronous.** No tokio, async, sqlx, axum, hyper, tower, reqwest, clap or `triad-cli` in a domain crate of *this repository* (`scripts/check.sh` enforces it here). A `cargo triad new` project is one package: the domain and the thin `src/bin/triad.rs` share it, so that package does depend on `triad-cli`, and the denylist does not run there. Keep `decide` and `evolve` free of I/O anyway. They take no clock, no randomness and no I/O; use `ctx` (`now_ms`, `actor`, `tenant`, `aggregate_id`, `correlation_id`, `causation_id`) or values passed in the command. Async code in this repository goes in a crate marked `[package.metadata.triad] role = "adapter"`.
2. **Every command needs a scenario.** When you add a variant, add it to `declaration()` and add a scenario. `check` prints the stub.
3. **Declare** what each command may `emits` and `errors`. Undeclared behaviour fails in scenarios, and at runtime it is refused (`triad.undeclared_behaviour`, nothing saved).
4. **Use serde's default external tagging** for command and event enums. Never use `#[serde(tag/untagged/flatten/skip/other)]` or `#[schemars(skip)]` on them.
5. **Error codes** are `area.snake_case`, unique per app, and never `triad.*`. Give each one `.http(status)` and a `.hint(..)` written for the caller.
6. **Start scenarios with `Self::scenario("…")`.** Mark scenario-building helpers `#[track_caller]`. Rename every `TODO…` stub.
7. **Every `when` needs an outcome:** `then_events`, `then_no_events` or `then_error`. `.at(ms)` and `.as_actor(..)` go **before** the `when` they affect.
8. **`evolve` is total.** Use saturating or checked arithmetic and never panic. Put validation in `decide`.
9. **Never hand-edit `triad.model.json`.** Regenerate it with `TRIAD_UPDATE=1 cargo test -p <app> --test snapshot`, then review the diff.
10. **Do not rename or remove a stored event, or add a required field, without an upcaster.** `cargo triad check --against triad.model.json` fails when the committed catalog would no longer load. Bump `EventDecl::version` and register `upcast_from` (or `upcast_renamed_from` for a rename), or add `#[serde(default)]` so the new field is not required. See [patterns.md](patterns.md).

## 4. Recipes

### Add a command to an existing aggregate

Example: `Task.Rename { title }`.

1. Add `Rename { title: String }` to `TaskCommand`, and an event `Renamed { title: String }` to `TaskEvent`.
2. Run `check --json`. You get `command_not_declared` and `event_not_declared`, each with a stub such as `.command(CommandDecl::new("Rename"))`.
3. Declare the command with `.doc`, `.emits(["Renamed"])` and `.errors([...])`. Declare the event with `.event(EventDecl::new("Renamed").doc(..))`.
4. Handle `Rename` in `decide`. Reuse `task.invalid_title` and `task.not_created`, or add new codes; a new code also needs a variant in `TaskError`, a `code()` arm and an `ErrorDecl`. Handle `Renamed` in `evolve`.
5. Run `check --json --strict`. You get `command_without_scenario` with a stub. Write scenarios for the happy path and for **each** declared error, because strict mode demands it.
6. Regenerate the snapshot, then run `scripts/check.sh`.

### Add a new aggregate

Follow [tutorial.md](tutorial.md) steps 1–8. In short:

- write the enums and the error type;
- implement `Aggregate` and `Spec`;
- register it in `app()` with `.aggregate::<X>(Persistence::…)`;
- add `tests/spec.rs` (`assert_passes`) and the snapshot test.

### Self-contained blocks

ADR 0005 is implemented. A command is one block: route, summary, input, emitted event, rejections, `decide`, and behaviors. `evolve` stays on the aggregate. Bank is the example (`examples/bank/src/commands.rs`).

```rust
command::<Account>("Withdraw")
    .post("/accounts/{id}/withdraw")
    .summary("Withdraw money")
    .input::<Withdraw>()
    .emits::<Withdrawn>()
    .rejects(AccountError::NotOpen, 409, "Send Open first.")
    .decide(|account, input| { /* Ok(one event) or Err(a declared error) */ })
    .behaviors(|scenario| vec![
        scenario("rejected when closed")
            .when(Withdraw { amount_cents: cents(1) })
            .then("command is rejected with not_open")
            .and("response status is 409"),
    ])
```

Register with `bind_aggregate!(Account, AccountCommand, account)` and `App::aggregate::<Account>(...)`. That macro implements the legacy `Aggregate` + `Spec` traits, so the runtime, HTTP and the web UI keep one path. `App::projection_block(account_balance())` installs a projection block (`bind_projection!` implements `Projection`). `App::query(balance())` takes the query block. `App::process(...)` registers a process. Odd routes use `triad_http::endpoint` (bank-server's `/healthz`).

`triad test` is `check`: it runs every behavior. Phrases are the table in [design/adr-0005-blocks.md](../design/adr-0005-blocks.md) (`command emits`, `command is rejected with`, `event has`, `state has`, `response status is`, `response body has`, `response body is empty`, `sends …`, `sends no commands`). Prefer the typed helpers, which record that same phrase: `.then_emits::<Withdrawn>()`, `.then_rejected(AccountError::NotOpen)`, `.then_status(409)`, `.and_event_has("amount_cents", 120)`, `.and_state_has("balance_cents", -70)`. The gate matches a status only when the phrase parses as that status, so `response status is 2000` does not cover 200. A routed command must mention every status it can return (200 and each rejection's status). A block query must mention 200, plus 404 when it is `by_key`, plus 401 when it has `authorize`.

Where the code differs from the prototype in the ADR:

- Command names are the serde wire names (`Withdraw`), which are PascalCase. `"withdraw"` fails the existing name gate and would rename `Account.Withdraw`.
- One `.emits` makes `decide` return that event. A second `.emits` makes `decide` return `Vec<Event>`, checked at run time like undeclared behaviour. `.decide_with_ctx` passes `Ctx`.
- `events!` / `commands!` build externally tagged newtype enums (same JSON as a struct variant). Bank keeps struct variants so `AccountEvent::Opened { owner, .. }` across the workspace still matches. Stored JSON is unchanged.
- The legacy trait is not deprecated yet. Ledger, tasks and dunning still use it through 0.3. Deprecate it once they move. Do not remove it in 0.2.
- `App::projection::<T>(lifecycle)` keeps its name. A block uses `App::projection_block`.
- Query `authorize` takes `HeaderView` and returns `blocks::Problem`, not axum types, so the domain crate stays free of HTTP crates. `Api::query` maps that to problem+json.
- Command success is HTTP 200. The generic `POST /{base}/{id}/commands` route stays.
- AsyncAPI is still planned. Blocks feed the OpenAPI document, the catalog, the gate, projections, live queries and the dev dashboard.
- Bank has no process. A process would add a stored event. `crates/triad-core/tests/blocks.rs` covers one.

### Expose an aggregate over HTTP (adapter crate)

```rust
let runtime = Arc::new(Runtime::new(&my_domain::app(), store)); // MemoryStore or PostgresStore
let router = aggregate_routes::<MyAgg, S>("/things").merge(model_routes()).with_state(runtime);
```

This gives:

- `POST /things/{id}/commands`, whose body is one externally tagged command;
- `GET /things/{id}`;
- `GET /model`.

Errors are problem+json with your declared status, hint and the serialized error (`error`). See [`examples/tasks-server`](../examples/tasks-server/src/main.rs) and [`examples/bank-server`](../examples/bank-server/src/lib.rs).

### Switch persistence

Change `Persistence::EventSourced` to `Persistence::StateStored` (or the reverse) in `app()`. No domain code changes. Existing stored data does **not** migrate between modes.

## 5. Reading failures

- `check --json` returns `violations[]`, each with `kind` (a closed set; see [cli.md](cli.md#check-scenarios-and-the-coverage-gate)), `severity`, `aggregate`, `command`, `scenario`, `source` (file:line), `message` and an optional `stub`.
- A failing `assert_passes` (from `cargo test`) panics with JSON. It includes `failing_scenarios[]` with `given`, `state_before`, each step's command, `ctx`, `declaration`, `expected` vs `actual`, and a `next` command. See [testing.md](testing.md#reading-a-failure).

Fix the cause the message names. Do not weaken the expectation unless the behaviour change is intended, and then say so.

## 6. Running services and infrastructure

| Goal | Command | Needs |
|---|---|---|
| In-memory service | `cargo run -p bank-server` | nothing |
| Postgres | `DATABASE_URL=postgres://… cargo run -p bank-server` | a Postgres |
| Postgres tests | `TRIAD_TEST_DATABASE_URL=postgres://… cargo test -p triad-store-postgres` | a Postgres |
| AWS emulation smoke test | `examples/local-ministack/smoke.sh` | MiniStack on :4566, `terraform`, and the `aws` CLI. The script applies `examples/aws-deploy/envs/local` |
| Full local stack | `cd examples/docker && make up` | Docker. `make up` applies the same local Terraform |
| Docs and examples checks | `scripts/check-docs.sh` | Python 3; optional tools are skipped if missing |

**Never run Terraform `apply`/`destroy` of `examples/aws-deploy/terraform`, `envs/dev`, `envs/prod` or `envs/bootstrap`, or anything against a real AWS account, unless a human asked for exactly that.** Applying `examples/aws-deploy/envs/local` to MiniStack is the emulator path. `terraform validate` needs no credentials and is always safe. `.github/workflows/aws-plan.yml` only plans.

## 7. Things that do not exist yet (do not call them)

None of these exist yet:

- `#[derive(Model)]` (the smaller `#[derive(Variants)]` and `#[derive(DomainError)]` exist);
- `triad test`, `triad diff` (the snapshot diff and `check --against` exist; a `triad diff` command does not);
- the `affected`, `path` and `explain_error` queries;
- MCP resources and prompts (the `cargo triad mcp` server has tools only);
- property tests (`triad-test`) and simulation (`triad-sim`);
- AsyncAPI output (OpenAPI exists: `describe --openapi`);
- persistent snapshots (`Runtime::with_state_cache` is in memory);
- a built-in identity system (`AggregateRoute::authorize` is the hook);
- SNS fan-out or other brokers;
- generated IaC.

`cargo install cargo-triad` from crates.io installs 0.1.0. This repository is 0.2.0 and is not published; see [upgrading.md](upgrading.md). Projections, policies, idempotency keys and timers are in [patterns.md](patterns.md).

If a task needs one of them, say that it is planned (see [status.md](status.md)) and propose a manual alternative.
