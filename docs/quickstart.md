# Quickstart (10 minutes)

The goal: install the tooling once, create a project, ask the model questions, add a command, and watch the gate catch what you forgot. You need only Rust: no database, no Docker, no AWS, and no clone of this repository.

Everything on this page **works today**, with one exception that is labelled: `cargo install cargo-triad` from crates.io is **planned** (the crates are not published). Every command and every block of output below was produced by running it on 2026-12-03; the blocks marked "checked" are re-run by `scripts/check-docs.sh` in CI.

## 0. Prerequisites

- Rust stable, installed with [rustup](https://rustup.rs). MSRV is 1.85.
- `git`, and read access to `github.com/justhamade/triad-rs`, which is **private for now**.

## 1. Install

triad-rs is a framework, so you install its tooling and depend on its crates instead of cloning it. This is the usual Rust pattern: `cargo install` puts a `cargo-triad` program into `~/.cargo/bin`, and Cargo runs any `cargo-<name>` program as `cargo <name>` (the same way `cargo nextest` and `sqlx-cli` work).

```sh
cargo install --git https://github.com/justhamade/triad-rs cargo-triad
```

Until the `docs-examples` branch is merged to `main`, add `--branch docs-examples` to that command (and to `cargo triad new` below). Once the crates are on crates.io (**planned**, [publishing.md](publishing.md)), this becomes `cargo install cargo-triad`.

The build takes a few seconds (one small crate and `serde_json`). Make sure `~/.cargo/bin` is on your `PATH`; rustup adds it for you. Check it:

```console
$ cargo triad --version
cargo-triad 0.1.0
```

### The repository is private: Cargo needs your Git credentials

Without credentials Cargo fails with `failed to acquire username/password from local configuration`. Either of these fixes it (both tested on 2026-12-03):

```sh
gh auth setup-git                           # once; uses your GitHub CLI login as Git's credential helper
# or: make Cargo call the git CLI, so everything git can authenticate with works (SSH keys, a credential manager)
export CARGO_NET_GIT_FETCH_WITH_CLI=true
```

`cargo install` builds into a temporary directory and does not touch your projects. To try it without installing into `~/.cargo`, add `--root /tmp/triad-try` and put `/tmp/triad-try/bin` on your `PATH`.

## 2. Create a project

```sh
cargo triad new my-app
cd my-app
```

```text
Created `my-app` in ./my-app (16 files; triad-core and triad-cli from git https://github.com/justhamade/triad-rs).

Next:
  cd my-app
  cargo triad check
  cargo triad describe
```

`my-app` is an ordinary standalone Cargo package (no workspace). It contains a small `Task` aggregate with six scenarios, a two-line `triad` binary that `cargo triad` runs, `tests/spec.rs` so `cargo test` runs the scenarios too, `AGENTS.md` and `CLAUDE.md` for coding agents, and the triad skills in `.claude/skills/`. `cargo triad doctor` checks the toolchain and the wiring.

`cargo triad new` takes the source of the framework crates as options: `--git URL` and one of `--branch`/`--tag`/`--rev`. (`--version` is refused until the crates are published; the published names are `triad-rs-core` and `triad-rs-cli`, see [publishing.md](publishing.md#crate-names).) The generated `Cargo.toml` depends on the framework like any other Rust project (shown for the default source; with `--branch docs-examples` each git dependency also carries `branch = "docs-examples"`):

```toml
[dependencies]
triad-core = { package = "triad-rs-core", git = "https://github.com/justhamade/triad-rs" }
triad-cli = { package = "triad-rs-cli", git = "https://github.com/justhamade/triad-rs" }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
schemars = "1"
thiserror = "2"
```

You can add triad to an existing crate yourself with `cargo add --git https://github.com/justhamade/triad-rs triad-rs-core triad-rs-cli` (the libraries are still `use triad_core` / `use triad_cli`). Do not use `cargo add triad-core` or `triad-cli` from crates.io: those names belong to an unrelated project, see [publishing.md](publishing.md#crate-names).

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

## 6. Run an example as a service (needs the clone)

This step uses the bank example, so it needs a clone of the repository (the scaffolded project has no server yet; an HTTP server template is **planned**):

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
