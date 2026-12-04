# Quickstart (10 minutes)

The goal: install the tooling once, create a project, ask the model questions, add a command, and watch the gate catch what you forgot. You need only Rust: no database, no Docker, no AWS, and no clone of this repository.

Everything on this page **works today**. `cargo install cargo-triad` from crates.io installs 0.1.0. This repository is 0.2.0 and is not published ([upgrading.md](upgrading.md)). Every command and every block of output below was produced by running the binary from this checkout; the blocks marked "checked" are re-run by `scripts/check-docs.sh` in CI.

## 0. Prerequisites

- Rust stable, installed with [rustup](https://rustup.rs). MSRV is 1.85.

## 1. Install

triad-rs is a framework, so you install its tooling and depend on its crates instead of cloning it. This is the usual Rust pattern: `cargo install` puts a `cargo-triad` program into `~/.cargo/bin`, and Cargo runs any `cargo-<name>` program as `cargo <name>` (the same way `cargo nextest` and `sqlx-cli` work).

```sh
cargo install cargo-triad
```

The build takes a few seconds (one small crate and `serde_json`). Make sure `~/.cargo/bin` is on your `PATH`; rustup adds it for you. Check it:

```console
$ cargo triad --version
cargo-triad 0.2.0
```

That `0.2.0` is this repository's binary. The crates.io install still prints `0.1.0` until 0.2.0 is published. `cargo triad new` pins the `triad-rs-*` crates at the binary's version, so a binary built here writes `version = "=0.2.0"`, which crates.io cannot resolve yet. Until the release, install 0.1.0 from crates.io or pass `--version 0.1.0`. Contributors who want this tree use `cargo triad new my-app --git https://github.com/justhamade/triad-rs --rev <sha>` or `--path-to-triad`.

`cargo install` builds into a temporary directory and does not touch your projects. To try it without installing into `~/.cargo`, add `--root /tmp/triad-try` and put `/tmp/triad-try/bin` on your `PATH`.

## 2. Create a project

<!-- check-cwd: @tmp -->
```console
$ cargo triad new my-app
Created `my-app` in ./my-app (17 files; triad-core and triad-cli from crates.io =0.2.0).

Next:
  cd my-app
  cargo triad check
  cargo triad describe
```

`my-app` is an ordinary standalone Cargo package (no workspace). It contains a small `Task` aggregate with six scenarios, a two-line `triad` binary that `cargo triad` runs, `tests/spec.rs` so `cargo test` runs the scenarios too, `AGENTS.md` and `CLAUDE.md` for coding agents, and the triad skills in `.claude/skills/`. `cargo triad doctor` checks the toolchain and the wiring.

By default `cargo triad new` pins the framework crates to its own version on crates.io. `--version X.Y.Z` pins another release (`--version 0.1.0` until 0.2.0 is published), and `--git URL` with one of `--branch`/`--tag`/`--rev` uses a checkout. `--with http` also writes an HTTP server (step 6). The generated `Cargo.toml` depends on the framework like any other Rust project:

```toml
[dependencies]
triad-core = { package = "triad-rs-core", version = "=0.2.0" }
triad-cli = { package = "triad-rs-cli", version = "=0.2.0" }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
schemars = "1"
thiserror = "2"
```

You can add triad to an existing crate yourself with `cargo add triad-rs-core@=0.1.0 triad-rs-cli@=0.1.0` and rename the dependencies to `triad-core` / `triad-cli` in `Cargo.toml` (`package = "triad-rs-core"`). `cargo triad new` writes that for you. Do not `cargo add triad-core` or `triad-cli`: those names on crates.io belong to an unrelated project, see [publishing.md](publishing.md#crate-names).

## 3. Run the gate and look at the model

<!-- check-cwd: @my-app -->
```console
$ cargo triad check
6 scenarios, 0 failed, PASS
```

The first build compiles the framework, which takes a few seconds; later runs are instant. Exit codes: `0` pass, `1` gate failed, `2` usage error.

<!-- check-cwd: @my-app -->
```console
$ cargo triad describe
my-app (fnv1a64:4765d08b0319e4b3)
- Task [state_stored]: A to-do task that can be completed.
    commands: Create, Complete
    events:   Created, Completed
scenario coverage: 2/2
```

`describe` prints the model. The hash changes whenever the model does. The same data is available as JSON for tools (`cargo triad describe --json --no-schemas`).

<!-- check-cwd: @my-app -->
```console
$ cargo triad query uncovered_commands
[]
```

`[]` means every command has a scenario. This is the to-do list an agent reads. Two more you will use: `cargo triad query scenarios_for Task.Complete` and `cargo triad query list_aggregates`. [cli.md](cli.md) shows each output format.

## 4. Add a command and a scenario

Add a `Reopen` command to `src/lib.rs`. The model has four places to change: the command, the event it emits, the error it can return, and `decide`/`evolve` plus the declaration.

```rust
pub enum TaskCommand {
    // ...
    /// Mark a done task as not done again.
    Reopen,
}

pub enum TaskEvent {
    // ...
    /// The task was reopened.
    Reopened,
}

pub enum TaskError {
    // ...
    /// `Reopen` on a task that is not done.
    #[error("task is not done")]
    NotDone,
}
```

In `TaskError::code()` add `Self::NotDone => "task.not_done"`. In `decide`, add the rules, and in `evolve` apply the event:

```rust
(Status::New, TaskCommand::Reopen) => Err(TaskError::NotCreated),
(Status::Open, TaskCommand::Reopen) => Err(TaskError::NotDone),
(Status::Done, TaskCommand::Reopen) => Ok(vec![TaskEvent::Reopened]),
// in evolve:
TaskEvent::Reopened => {
    self.status = Status::Open;
    self.completed_at_ms = None;
}
```

Declare it, so the catalog and the gate know about it:

```rust
.command(
    CommandDecl::new("Reopen")
        .doc("Mark a done task as not done.")
        .emits(["Reopened"])
        .errors(["task.not_created", "task.not_done"]),
)
.event(EventDecl::new("Reopened").doc("The task was reopened."))
.error(ErrorDecl::new("task.not_done").http(409))
```

Now run the gate **before** writing any scenario. This is real output from that state:

```text
$ cargo triad check
error command_without_scenario: command `Task.Reopen` has no scenario; add one to `Spec::scenarios()` for `Task` (stub attached)
  stub:
    Self::scenario("TODO Reopen: describe the behaviour")
        .given([/* events */])
        .when(TaskCommand::Reopen)
        .then_events([/* events */])
warning error_never_exercised: error `task.not_done` is declared but no scenario triggers it
warning command_error_never_exercised: command `Reopen` declares error `task.not_created` but no scenario of that command triggers it
warning event_never_emitted: event `Reopened` is declared but no scenario emits it
6 scenarios, 0 failed, FAIL
$ echo $?
1
```

You cannot declare a command and forget to test it. The gate even hands you the stub to paste. Add three scenarios to `Task::scenarios()` (the helper `created("...")` and the alias `E` for `TaskEvent` are already in the file):

```rust
Self::scenario("Reopen a done task")
    .given([created("Buy milk"), E::Completed { at_ms: 1 }])
    .when(C::Reopen)
    .then_events([E::Reopened])
    .then_state("open again, no completion time", |t| {
        t.status == Status::Open && t.completed_at_ms.is_none()
    }),
Self::scenario("Reopening an open task is rejected")
    .given([created("Buy milk")])
    .when(C::Reopen)
    .then_error("task.not_done"),
Self::scenario("Reopening a task that was never created is rejected")
    .when(C::Reopen)
    .then_error("task.not_created"),
```

Run the gate again with `--strict`, which is what `cargo test` enforces too:

```text
$ cargo triad check --strict
9 scenarios, 0 failed, PASS
```

```text
$ cargo triad describe
my-app (fnv1a64:4ac2cab8951f82c4)
- Task [state_stored]: A to-do task that can be completed.
    commands: Create, Complete, Reopen
    events:   Created, Completed, Reopened
scenario coverage: 3/3
```

These two blocks, and the failing one above, come from a real session on 2026-12-03; the exact edit is replayed by the `cargo-triad` end-to-end tests (`crates/cargo-triad/tests/e2e.rs`) so it cannot rot. Run `cargo test` to see the same scenarios as Rust tests, and `cargo triad doctor` to check the wiring.

## 5. Use your coding agent

The project ships `AGENTS.md`, `CLAUDE.md` and `.claude/skills/`. Open it in Claude Code or any agent that reads `AGENTS.md` and ask for the next command. The agent runs `cargo triad describe` and `cargo triad query uncovered_commands` instead of grepping, and `cargo triad check --json --strict` tells it what is missing. See [ai-agent-guide.md](ai-agent-guide.md).

## 6. Serve it over HTTP

`cargo triad new my-api --with http` writes the same project plus `src/bin/server.rs` (`--with postgres` adds Postgres when `DATABASE_URL` is set). This needs a 0.2.0 `cargo-triad`, so until that release use one built from a clone with `--path-to-triad` or `--git`. The server is about ten lines on [`triad_http::Api`](../crates/triad-http/src/api.rs):

```rust
let runtime = Arc::new(Runtime::new(&my_api::app(), MemoryStore::new()));
let app = Api::new(runtime).aggregate::<Task>().dev_dashboard().build();
axum::serve(tokio::net::TcpListener::bind("127.0.0.1:3000").await?, app).await
```

```sh
cargo run --bin server
curl -s -X POST localhost:3000/tasks/t1/commands -H 'content-type: application/json' \
  -d '{"Create":{"title":"Buy milk"}}'
curl -s localhost:3000/openapi.json   # OpenAPI 3.1 for the routes above
```

Open <http://127.0.0.1:3000/_triad> for the **dev dashboard**. It lets you browse the model, send commands from forms filled in from the schema, read a stream's events and tail the global log. The dashboard is unauthenticated, so remove `.dev_dashboard()` before you deploy. `cargo triad dev` reruns the gate on every save and restarts the server, and `cargo triad add aggregate Invoice` adds a second aggregate that already passes the gate ([cli.md](cli.md#cargo-triad-add-aggregate)).

### The bank example (needs the clone)

The bank example adds Postgres, an outbox relay to SQS and an S3 export:

```sh
git clone https://github.com/justhamade/triad-rs && cd triad-rs
cargo run -p bank-server
```

With no `DATABASE_URL`, it uses an in-memory store and says so in its JSON log. In a second terminal:

```sh
curl -s -X POST localhost:8080/accounts/acc-1/commands \
  -H 'content-type: application/json' \
  -d '{"Open":{"owner":"ada","overdraft_limit_cents":0}}'
curl -s -X POST localhost:8080/accounts/acc-1/commands \
  -H 'content-type: application/json' -d '{"Deposit":{"amount_cents":500}}'
curl -s -X POST localhost:8080/accounts/acc-1/commands \
  -H 'content-type: application/json' -d '{"Withdraw":{"amount_cents":9999}}'
curl -s localhost:8080/accounts/acc-1
```

The rejected withdrawal comes back as `422 application/problem+json`. The status and the hint come from the aggregate's declaration, and `error` is the serialized domain error, so the hint's `available_cents` is a real field:

```json
{"code":"account.insufficient_funds","detail":"withdrawing 9999 exceeds available 500","error":{"InsufficientFunds":{"available_cents":500,"requested_cents":9999}},"hint":"Retry with an amount <= available_cents in the error.","status":422,"title":"Unprocessable Entity","type":"about:blank"}
```

Stop the server with Ctrl-C (it shuts down gracefully).

## Working on triad-rs itself, or running the examples

You do not need a clone to build with triad-rs. You do need one to contribute, and the bundled examples (`bank`, `ledger`, `tasks`) are runnable from it. See [CONTRIBUTING.md](../CONTRIBUTING.md) (it starts with `scripts/check.sh`).

## Where next

| You want to… | Read |
|---|---|
| Build your own aggregate step by step | [tutorial.md](tutorial.md) |
| Go from a vague idea to a first model | [discovery.md](discovery.md) |
| Bring an existing service over | [migration.md](migration.md) |
| Understand the moving parts | [concepts.md](concepts.md) |
| Use Postgres, Ministack, Docker or AWS | [infra.md](infra.md) |
| Let Claude Code or another agent do the work | [ai-agent-guide.md](ai-agent-guide.md), [skills.md](skills.md) |
| Know what's real and what's not | [status.md](status.md) |
