# Quickstart (10 minutes)

Install the published tool, create a project that builds from crates.io, run the gate, then add a command and watch the gate catch what you forgot. You need only Rust: no database, no Docker, and no clone.

This page is crates.io **0.1.0** from start to finish. Commands that exist only in this repository are [unreleased.md](unreleased.md).

Self-contained blocks (one command, its route, its rule and its scenarios in one place) are in this repository, not in 0.1.0. See [ADR 0005](adr/0005-self-contained-ddd-blocks.md) and [the agent guide](ai-agent-guide.md#self-contained-blocks). `examples/bank` is written that way. `triad test` runs those scenarios.

## 0. Prerequisites

- Rust stable, installed with [rustup](https://rustup.rs). MSRV is 1.85.

## 1. Install and create a project

`cargo install` puts `cargo-triad` on your `PATH`. Run `new` outside any Cargo workspace.

```sh
cargo install cargo-triad
cargo triad --version
cargo triad new my-app
cd my-app
```

```text
cargo-triad 0.1.0
```

```text
Created `my-app` in ./my-app (16 files; triad-core and triad-cli from git https://github.com/justhamade/triad-rs).
```

That git URL is this private repository. The published tool rejects `--version` (exit 2). Replace the two dependency lines in `my-app/Cargo.toml`:

```toml
triad-core = { package = "triad-rs-core", version = "=0.1.0" }
triad-cli = { package = "triad-rs-cli", version = "=0.1.0" }
```

Do not `cargo add triad-core` or `triad-cli`. Those names on crates.io belong to another project ([publishing.md](publishing.md#crate-names)).

```sh
cargo triad check
cargo triad describe
cargo triad query uncovered_commands
```

```text
6 scenarios, 0 failed, PASS
```

`describe` prints a `Task` with commands `Create` and `Complete`. The hash in parentheses changes whenever the model does. `uncovered_commands` prints `[]`, which means every command has a scenario.

`my-app` also has `tests/spec.rs`, `AGENTS.md`, `CLAUDE.md` and skills in `.claude/skills/`. `cargo triad doctor` checks the toolchain and the wiring.

This page's `cargo triad new` is the published 0.1.0 tool, which does not write supply-chain files. A project from this repository's binary does: `deny.toml`, `SECURITY.md`, Dependabot and GitHub Actions. The generated README has the commands. See [unreleased](unreleased.md).

A server-rendered UI is `cargo triad new my-app --with web` from this repository's binary, not from the published 0.1.0 tool. The walk is [web.md](web.md).

On this 0.1.0 tool, `cargo triad add aggregate Invoice` exits 2. The first line is:

```text
error: unknown command `add`
```

## 2. Add a command and a scenario

Add a `Reopen` command to `src/lib.rs`. Change the command, the event, the error, `decide`, `evolve`, and the declaration.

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

Put the new command declaration after `Complete` and before the events, the new event after `Completed`, and the new error after `task.already_done`. A different order changes the model hash. The names and the coverage do not.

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

Run the gate **before** writing any scenario:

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

Add three scenarios to `Task::scenarios()` (the helper `created("...")` and the alias `E` for `TaskEvent` are already in the file):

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

That hash is this edit, replayed by `crates/cargo-triad/tests/e2e.rs`. `cargo test` runs the scenarios as Rust tests.

## 3. Use your coding agent

The project ships `AGENTS.md`, `CLAUDE.md` and `.claude/skills/`. The agent should run `cargo triad describe` and `cargo triad query uncovered_commands` instead of grepping. See [ai-agent-guide.md](ai-agent-guide.md).

## Where next

| You want to… | Read |
|---|---|
| Use `add`, `dev`, `--with`, OpenAPI or `mcp` | [unreleased.md](unreleased.md) |
| Build an aggregate from an empty file | [tutorial.md](tutorial.md) |
| Go from a vague idea to a first model | [discovery.md](discovery.md) |
| Bring an existing service over | [migration.md](migration.md) |
| Understand the moving parts | [concepts.md](concepts.md) |
| Use Postgres, Ministack, Docker or AWS | [infra.md](infra.md) |
| Know what is on crates.io and what is only in this tree | [status.md](status.md) |
