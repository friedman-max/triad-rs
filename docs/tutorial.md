# Tutorial: build a to-do aggregate from scratch

You will build `Task`, a to-do item that can be created, completed and reopened. You start with an empty crate and finish with a tested model, a CLI, and an HTTP service that persists to Postgres.

- **Every step works today.** The output shown was produced by running the step on 2026-12-03. The finished code is committed as [`examples/tasks`](../examples/tasks), [`examples/tasks-triad`](../examples/tasks-triad) and [`examples/tasks-server`](../examples/tasks-server), so CI keeps it compiling.
- **Time:** about 45 minutes. **Prerequisites:** the [quickstart](quickstart.md), and basic Rust (enums, traits, `match`).

| Step | You get |
|---|---|
| 1 | A project (standalone with `cargo triad new`, or a crate in the clone) |
| 2 | State, commands and events |
| 3 | Errors with stable codes |
| 4 | `decide`, `evolve`, the declaration and an invariant |
| 5 | The registry and a `triad` binary, plus your first gate run (it fails, on purpose) |
| 6 | A failing scenario, and how to read it |
| 7 | All scenarios, and a passing strict gate |
| 8 | Tests and the committed model snapshot |
| 9 | An HTTP service |
| 10 | Postgres persistence |
| 11 | A server-rendered UI (this repository's binary; not the published 0.1.0 tool) |

> **Where do you build it?** Two ways. The model code is the same. If you only want a project that already passes the gate, stop after the [quickstart](quickstart.md). This tutorial writes the aggregate by hand.
>
> - **A. Standalone.** Follow the [quickstart install](quickstart.md#1-install-and-create-a-project). The published 0.1.0 `cargo triad new` writes a git dependency; replace it with `version = "=0.1.0"` as that page shows, or use this repository's binary with `cargo triad new tasks --version 0.1.0`. Commands below are written `cargo triad -p tasks-triad ...`. In a standalone project, drop `-p tasks-triad`. Steps 9 and 10 need the HTTP and Postgres crates. On 0.1.0 those crates exist, but `cargo triad new --with postgres` exists only in this tree's binary. A 0.1.0 project does not have `#[derive(Variants, DomainError)]`; this tutorial writes the declaration by hand, which 0.1.0 accepts.
> - **B. In a clone of this repository.** What CI checks. The `$ ` blocks below are re-run from the clone by `scripts/check-docs.sh`. See [CONTRIBUTING.md](../CONTRIBUTING.md).
>
> The finished `examples/tasks/src/lib.rs`, dropped into a project from this tree's `cargo triad new tasks`, passes `cargo triad check --strict` with 9 scenarios. Step 8's snapshot test is written for the clone. In a standalone project, the generated `tests/spec.rs` is the spec test, and the snapshot file is optional.

## Step 1 — create the project

**Option A, standalone:**

```sh
cargo triad new tasks
cd tasks
```

The scaffold already has the `Cargo.toml` dependencies, `tests/spec.rs` (Step 8) and `src/bin/triad.rs` (Step 5), and a sample `Task` in `src/lib.rs`. Empty `src/lib.rs`: the steps below write the same aggregate yourself, one piece at a time. Skip the rest of this step and Step 5's second crate.

**Option B, a crate in the clone.** A **domain crate** holds only pure, synchronous code. The denylist in `scripts/check.sh` fails the build if it pulls in tokio, axum, sqlx and the like.

```sh
mkdir -p examples/tasks/src examples/tasks/tests
```

`examples/tasks/Cargo.toml`:

```toml
[package]
name = "tasks"
description = "The docs/tutorial.md example: a to-do task aggregate."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[dependencies]
triad-core.workspace = true
serde.workspace = true
schemars.workspace = true
thiserror.workspace = true
serde_json.workspace = true

[lints]
workspace = true
```

Add `"examples/tasks"` to `members` in the root `Cargo.toml`.

## Step 2 — state, commands, events

Start `examples/tasks/src/lib.rs` with the prelude. It re-exports `Aggregate`, `Spec`, `Scenario`, `App`, the declaration builders, and the serde/schemars derives. Those derives expand to `::serde` and `::schemars` in *your* crate, so `serde` (with the `derive` feature) and `schemars` must be direct dependencies. The scaffold's `Cargo.toml` already lists them; a crate that depends only on `triad-core` and then writes `#[derive(JsonSchema)]` fails with `cannot find crate 'schemars'`.

```rust
//! A to-do task: the aggregate built step by step in `docs/tutorial.md`.

use thiserror::Error;
use triad_core::prelude::*;
```

Then add the types:

```rust
/// Lifecycle of a task.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Status {
    /// Not created yet (initial state).
    #[default]
    New,
    /// Created and not done.
    Open,
    /// Completed.
    Done,
}

/// A to-do task.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Task {
    /// Lifecycle status.
    pub status: Status,
    /// What needs doing.
    pub title: String,
    /// When it was completed (ms since the Unix epoch), if it is done.
    pub completed_at_ms: Option<i64>,
}

/// Commands accepted by [`Task`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub enum TaskCommand {
    /// Create the task.
    Create {
        /// What needs doing (1 to 200 characters).
        title: String,
    },
    /// Mark the task done.
    Complete,
    /// Mark a done task as not done again.
    Reopen,
}

/// Events emitted by [`Task`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub enum TaskEvent {
    /// The task was created.
    Created {
        /// What needs doing.
        title: String,
    },
    /// The task was completed.
    Completed {
        /// Completion time (ms since the Unix epoch), taken from the command context.
        at_ms: i64,
    },
    /// The task was reopened.
    Reopened,
}
```

Things to notice:

- **The lifecycle is explicit.** `Status::New` is the state before `Create`. `initial()` will return `Task::default()`.
- **Commands and events are enums** with serde's default external tagging. Never add `#[serde(tag = ...)]`, `untagged` or `flatten`; the gate rejects them. On the wire, `Create` is `{"Create":{"title":"…"}}` and the unit variant `Complete` is the JSON string `"Complete"`.
- **The event carries the time.** `Completed` has `at_ms`. `decide` copies it from `ctx.now_ms`, because `decide` may not read a clock itself.
- **Doc comments matter.** They end up in the catalog and in the JSON Schemas that agents read.

## Step 3 — errors with stable codes

```rust
/// Domain errors for [`Task`].
#[derive(Clone, Debug, PartialEq, Eq, Error, Serialize, JsonSchema)]
pub enum TaskError {
    /// `Create` on a task that exists.
    #[error("task already exists")]
    AlreadyExists,
    /// Any other command before `Create`.
    #[error("task has not been created")]
    NotCreated,
    /// The title is empty or longer than 200 characters.
    #[error("title must be 1 to 200 characters")]
    InvalidTitle,
    /// `Complete` on a done task.
    #[error("task is already done")]
    AlreadyDone,
    /// `Reopen` on a task that is not done.
    #[error("task is not done")]
    NotDone,
}

impl DomainError for TaskError {
    fn code(&self) -> &'static str {
        match self {
            Self::AlreadyExists => "task.already_exists",
            Self::NotCreated => "task.not_created",
            Self::InvalidTitle => "task.invalid_title",
            Self::AlreadyDone => "task.already_done",
            Self::NotDone => "task.not_done",
        }
    }
}
```

Codes have the form `area.snake_case` and must be unique across the app. The `triad.` prefix is reserved for the framework. The variant names never appear on the wire; the codes do.

## Step 4 — `decide`, `evolve`, the declaration, an invariant

```rust
impl Aggregate for Task {
    const NAME: &'static str = "Task";
    type Id = String;
    type Command = TaskCommand;
    type Event = TaskEvent;
    type Error = TaskError;

    fn initial() -> Self {
        Self::default()
    }

    fn decide(&self, command: &TaskCommand, ctx: &Ctx) -> Result<Vec<TaskEvent>, TaskError> {
        match (self.status, command) {
            (Status::New, TaskCommand::Create { title }) => {
                let length = title.trim().chars().count();
                if length == 0 || length > 200 {
                    return Err(TaskError::InvalidTitle);
                }
                Ok(vec![TaskEvent::Created {
                    title: title.trim().to_owned(),
                }])
            }
            (_, TaskCommand::Create { .. }) => Err(TaskError::AlreadyExists),
            (Status::New, _) => Err(TaskError::NotCreated),
            (Status::Open, TaskCommand::Complete) => {
                Ok(vec![TaskEvent::Completed { at_ms: ctx.now_ms }])
            }
            (Status::Done, TaskCommand::Complete) => Err(TaskError::AlreadyDone),
            (Status::Done, TaskCommand::Reopen) => Ok(vec![TaskEvent::Reopened]),
            (Status::Open, TaskCommand::Reopen) => Err(TaskError::NotDone),
        }
    }

    fn evolve(&mut self, event: &TaskEvent) {
        match event {
            TaskEvent::Created { title } => {
                self.status = Status::Open;
                self.title.clone_from(title);
            }
            TaskEvent::Completed { at_ms } => {
                self.status = Status::Done;
                self.completed_at_ms = Some(*at_ms);
            }
            TaskEvent::Reopened => {
                self.status = Status::Open;
                self.completed_at_ms = None;
            }
        }
    }

    fn declaration() -> Declaration {
        Declaration::new()
            .doc("A to-do task that can be completed and reopened.")
            .command(
                CommandDecl::new("Create")
                    .doc("Create the task with a title.")
                    .emits(["Created"])
                    .errors(["task.already_exists", "task.invalid_title"]),
            )
            .command(
                CommandDecl::new("Complete")
                    .doc("Mark the task done.")
                    .emits(["Completed"])
                    .errors(["task.not_created", "task.already_done"]),
            )
            .command(
                CommandDecl::new("Reopen")
                    .doc("Mark a done task as not done.")
                    .emits(["Reopened"])
                    .errors(["task.not_created", "task.not_done"]),
            )
            .event(EventDecl::new("Created").doc("The task was created."))
            .event(EventDecl::new("Completed").doc("The task was completed."))
            .event(EventDecl::new("Reopened").doc("The task was reopened."))
            .error(
                ErrorDecl::new("task.already_exists")
                    .http(409)
                    .hint("Use a new id."),
            )
            .error(
                ErrorDecl::new("task.not_created")
                    .http(404)
                    .hint("Send Create first."),
            )
            .error(
                ErrorDecl::new("task.invalid_title")
                    .http(422)
                    .hint("Send a title of 1 to 200 characters."),
            )
            .error(ErrorDecl::new("task.already_done").http(409))
            .error(ErrorDecl::new("task.not_done").http(409))
    }

    fn invariants() -> Vec<Invariant<Self>> {
        vec![Invariant::new(
            "done_has_completion_time",
            "A task is done exactly when it has a completion time.",
            |t| (t.status == Status::Done) == t.completed_at_ms.is_some(),
        )]
    }
}
```

- **`decide`** matches on `(status, command)`, so every combination is handled. It returns `Ok(events)` to accept or `Err(error)` to reject. It trims the title before validating it, so `"  Buy milk "` is stored as `"Buy milk"`.
- **`evolve`** only applies facts. It never validates and never fails.
- **`declaration()`** is the public contract:
  - each command lists what it may emit and which error codes it may return;
  - each error has an HTTP status and an optional hint;
  - `task.not_created` is 404, because to a client a task that was never created does not exist.
- **The invariant** ties `status` to `completed_at_ms`. It is checked after every event in every scenario, and by the runtime before anything is saved.

## Step 5 — register it, add a `triad` binary, run the gate

Every aggregate implements `Spec`. Start with no scenarios, and register the aggregate in `app()`:

```rust
impl Spec for Task {
    fn scenarios() -> Vec<Scenario<Self>> {
        vec![]
    }
}

/// Everything registered in this application.
pub fn app() -> App {
    App::new("tasks")
        .runner("cargo run -q -p tasks-triad --")
        .aggregate::<Task>(Persistence::StateStored)
}
```

`Persistence::StateStored` stores the current row (and still writes events to the outbox). The bank example uses `EventSourced`. You can switch between them here without touching the domain code.

**Option A (standalone):** the binary exists already as `src/bin/triad.rs` (the same two lines, calling `tasks::app()`), and `cargo triad` finds it. Write `.runner("cargo triad")` in `app()` and go straight to the gate (`cargo triad check`).

**Option B (the clone):** the CLI is a tiny binary in its **own** crate, so the domain crate never depends on CLI code. Create `examples/tasks-triad/Cargo.toml`. The `*-triad` suffix exempts it from the denylist:

```toml
[package]
name = "tasks-triad"
description = "The `triad` binary for the tasks tutorial example."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[dependencies]
tasks = { path = "../tasks" }
triad-cli.workspace = true

[lints]
workspace = true
```

Then create `examples/tasks-triad/src/main.rs`:

```rust
//! `cargo triad -p tasks-triad check`
fn main() -> std::process::ExitCode {
    triad_cli::run(tasks::app(), std::env::args().skip(1))
}
```

Add `"examples/tasks-triad"` to the workspace members and run the gate:

```sh
cargo triad -p tasks-triad check
```

```text
error aggregate_without_scenarios: aggregate `Task` has no scenarios; add some to `Spec::scenarios()`
error command_without_scenario: command `Task.Create` has no scenario; add one to `Spec::scenarios()` for `Task` (stub attached)
  stub:
    Self::scenario("TODO Create: describe the behaviour")
        .given([/* events */])
        .when(TaskCommand::Create { title: /* String */ })
        .then_events([/* events */])
error command_without_scenario: command `Task.Complete` has no scenario; add one to `Spec::scenarios()` for `Task` (stub attached)
  stub:
    Self::scenario("TODO Complete: describe the behaviour")
        .given([/* events */])
        .when(TaskCommand::Complete)
        .then_events([/* events */])
error command_without_scenario: command `Task.Reopen` has no scenario; add one to `Spec::scenarios()` for `Task` (stub attached)
  stub:
    Self::scenario("TODO Reopen: describe the behaviour")
        .given([/* events */])
        .when(TaskCommand::Reopen)
        .then_events([/* events */])
warning error_never_exercised: error `task.already_exists` is declared but no scenario triggers it
warning error_never_exercised: error `task.not_created` is declared but no scenario triggers it
warning error_never_exercised: error `task.invalid_title` is declared but no scenario triggers it
warning error_never_exercised: error `task.already_done` is declared but no scenario triggers it
warning error_never_exercised: error `task.not_done` is declared but no scenario triggers it
warning event_never_emitted: event `Created` is declared but no scenario emits it
warning event_never_emitted: event `Completed` is declared but no scenario emits it
warning event_never_emitted: event `Reopened` is declared but no scenario emits it
0 scenarios, 0 failed, FAIL
```

The exit code is 1. This is the normal starting point. The gate lists exactly what is missing and gives you a **stub** for each command:

- **errors** fail the gate: here, no scenarios at all;
- **warnings** fail only in strict mode: here, declared errors and events that no scenario exercises.

## Step 6 — a first scenario, with a deliberate mistake

Replace `vec![]` with one scenario. The expected title has a trailing space, which is wrong:

```rust
Self::scenario("Create a task")
    .when(TaskCommand::Create {
        title: "Buy milk".into(),
    })
    .then_events([TaskEvent::Created {
        title: "Buy milk ".into(),
    }]),
```

```text
error scenario_failed: scenario `Create a task` (examples/tasks/src/lib.rs:197) failed: expected events [Created { title: "Buy milk " }], got [Created { title: "Buy milk" }]
error command_without_scenario: command `Task.Complete` has no scenario; add one to `Spec::scenarios()` for `Task` (stub attached)
  stub:
    Self::scenario("TODO Complete: describe the behaviour")
        .given([/* events */])
        .when(TaskCommand::Complete)
        .then_events([/* events */])
error command_without_scenario: command `Task.Reopen` has no scenario; add one to `Spec::scenarios()` for `Task` (stub attached)
  stub:
    Self::scenario("TODO Reopen: describe the behaviour")
        .given([/* events */])
        .when(TaskCommand::Reopen)
        .then_events([/* events */])
warning error_never_exercised: error `task.already_exists` is declared but no scenario triggers it
warning error_never_exercised: error `task.not_created` is declared but no scenario triggers it
warning error_never_exercised: error `task.invalid_title` is declared but no scenario triggers it
warning error_never_exercised: error `task.already_done` is declared but no scenario triggers it
warning error_never_exercised: error `task.not_done` is declared but no scenario triggers it
warning event_never_emitted: event `Completed` is declared but no scenario emits it
warning event_never_emitted: event `Reopened` is declared but no scenario emits it
1 scenarios, 1 failed, FAIL
```

The first line names the scenario, its file and line, what was expected and what happened. `check --json` returns the same information as structured data (`kind`, `aggregate`, `command`, `scenario`, `source`, `message`), which is what an agent should read.

## Step 7 — all the scenarios

Write one scenario per behaviour, covering the happy paths and every rejection:

```rust
fn created(title: &str) -> TaskEvent {
    TaskEvent::Created {
        title: title.into(),
    }
}

impl Spec for Task {
    fn scenarios() -> Vec<Scenario<Self>> {
        use TaskCommand as C;
        use TaskEvent as E;
        vec![
            Self::scenario("Create a task")
                .when(C::Create {
                    title: "  Buy milk ".into(),
                })
                .then_events([created("Buy milk")])
                .then_state("the title is trimmed", |t| t.title == "Buy milk"),
            Self::scenario("A blank title is rejected")
                .when(C::Create {
                    title: "   ".into(),
                })
                .then_error("task.invalid_title"),
            Self::scenario("Creating an existing task is rejected")
                .given([created("Buy milk")])
                .when(C::Create {
                    title: "Again".into(),
                })
                .then_error("task.already_exists"),
            Self::scenario("Complete records when it happened")
                .given([created("Buy milk")])
                .at(1_700_000_000_000)
                .when(C::Complete)
                .then_events([E::Completed {
                    at_ms: 1_700_000_000_000,
                }])
                .then_state("done with a time", |t| {
                    t.status == Status::Done && t.completed_at_ms == Some(1_700_000_000_000)
                }),
            Self::scenario("Completing twice is rejected")
                .given([created("Buy milk"), E::Completed { at_ms: 1 }])
                .when(C::Complete)
                .then_error("task.already_done"),
            Self::scenario("Completing a task that was never created is rejected")
                .when(C::Complete)
                .then_error("task.not_created"),
            Self::scenario("Reopen a done task")
                .given([created("Buy milk"), E::Completed { at_ms: 1 }])
                .when(C::Reopen)
                .then_events([E::Reopened])
                .then_state_eq(&Task {
                    status: Status::Open,
                    title: "Buy milk".into(),
                    completed_at_ms: None,
                }),
            Self::scenario("Reopening an open task is rejected")
                .given([created("Buy milk")])
                .when(C::Reopen)
                .then_error("task.not_done"),
            Self::scenario("Reopening a task that was never created is rejected")
                .when(C::Reopen)
                .then_error("task.not_created"),
        ]
    }
}
```

- `.at(1_700_000_000_000)` sets `ctx.now_ms` for the `when` steps that follow. The scenario stays deterministic.
- `then_state(label, predicate)` and `then_state_eq(&expected)` check the resulting state as well as the events.
- A small helper (`created`) keeps the scenarios readable. If a helper builds whole scenarios, mark it `#[track_caller]` so failures point at the call site.

```console
$ cargo triad -p tasks-triad check --strict
9 scenarios, 0 failed, PASS
```

## Step 8 — tests and the model snapshot

Two files make the gate part of `cargo test`. First, `examples/tasks/tests/spec.rs`:

```rust
#[test]
fn spec() {
    triad_core::assert_passes(&tasks::app()); // strict: warnings fail too
}
```

Second, `examples/tasks/tests/snapshot.rs` commits the model, so every change to commands, events, errors or docs shows up in review. Copy it from [`examples/tasks/tests/snapshot.rs`](../examples/tasks/tests/snapshot.rs). Create the snapshot once, then let the test compare against it:

```sh
TRIAD_UPDATE=1 cargo test -q -p tasks --test snapshot   # writes examples/tasks/triad.model.json
cargo test -q -p tasks                                   # spec + snapshot
scripts/check.sh                                         # everything, including the denylist
```

Never edit `triad.model.json` by hand. Regenerate it, then review the diff.

Look at what you built:

```console
$ cargo triad -p tasks-triad describe
tasks (fnv1a64:72db1447cea32d68)
- Task [state_stored]: A to-do task that can be completed and reopened.
    commands: Create, Complete, Reopen
    events:   Created, Completed, Reopened
scenario coverage: 3/3
```

## Step 9 — serve it over HTTP

HTTP is **adapter** code. It goes in its own crate, marked `role = "adapter"` so the denylist allows async dependencies. Create `examples/tasks-server/Cargo.toml`:

```toml
[package]
name = "tasks-server"
description = "The tutorial's last steps: the tasks aggregate over HTTP, in memory or on Postgres."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[package.metadata.triad]
role = "adapter"

[dependencies]
tasks = { path = "../tasks" }
# Option B, inside this repository. Option A (standalone) uses the crates.io names instead:
#   triad-runtime = { package = "triad-rs-runtime", version = "=0.1.0" }
#   triad-http = { package = "triad-rs-http", version = "=0.1.0" }
#   triad-store-postgres = { package = "triad-rs-store-postgres", version = "=0.1.0" }
triad-runtime = { path = "../../crates/triad-runtime" }
triad-http = { path = "../../crates/triad-http" }
triad-store-postgres = { path = "../../crates/triad-store-postgres" }
axum = { version = "0.8", default-features = false, features = ["json", "tokio", "http1"] }
tokio = { version = "1", features = ["macros", "rt-multi-thread", "net"] }

[lints]
workspace = true
```

Then add `"examples/tasks-server"` to the workspace members. This is the whole of `src/main.rs`. `serve` is generic over the store, and `main` picks the store from the environment (Step 10 uses the Postgres branch):

```rust
//! `cargo run -p tasks-server` (in-memory), or with `DATABASE_URL=postgres://...` (Postgres).
//! Then: `curl -X POST localhost:3000/tasks/t1/commands -d '{"Create":{"title":"Buy milk"}}'`.

use std::sync::Arc;

use tasks::Task;
use triad_http::{aggregate_routes, model_routes};
use triad_runtime::{MemoryStore, Runtime, Store};
use triad_store_postgres::PostgresStore;

/// Mounts the routes over any store and serves them on 127.0.0.1:3000.
async fn serve<S: Store + 'static>(store: S) -> std::io::Result<()> {
    // The registry decides what is allowed: persistence, commands, events, errors.
    let runtime = Arc::new(Runtime::new(&tasks::app(), store));
    let app = aggregate_routes::<Task, S>("/tasks")
        .merge(model_routes())
        .with_state(runtime);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
    println!("listening on http://127.0.0.1:3000");
    axum::serve(listener, app).await
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    match std::env::var("DATABASE_URL") {
        Ok(url) => {
            let store = PostgresStore::connect(&url)
                .await
                .map_err(std::io::Error::other)?;
            store.migrate().await.map_err(std::io::Error::other)?;
            println!("store: postgres");
            serve(store).await
        }
        Err(_) => {
            println!("store: in-memory (set DATABASE_URL for Postgres)");
            serve(MemoryStore::new()).await
        }
    }
}
```

`Runtime::new` reads the catalog. Persistence, allowed events and allowed errors all come from `app()`, not from the server code.

```sh
cargo run -q -p tasks-server
```

Then, in another terminal:

```text
$ curl -s -X POST localhost:3000/tasks/t1/commands -d '{"Create":{"title":"Buy milk"}}'
{"aggregate":"Task","events":[{"Created":{"title":"Buy milk"}}],"id":"t1","state":{"completed_at_ms":null,"status":"Open","title":"Buy milk"},"version":1}
$ curl -s -X POST localhost:3000/tasks/t1/commands -d '"Complete"'
{"aggregate":"Task","events":[{"Completed":{"at_ms":1796312508398}}],"id":"t1","state":{"completed_at_ms":1796312508398,"status":"Done","title":"Buy milk"},"version":2}
$ curl -s -i -X POST localhost:3000/tasks/t1/commands -d '"Complete"'
HTTP/1.1 409 Conflict
content-type: application/problem+json
content-length: 135
date: Thu, 03 Dec 2026 15:41:48 GMT

{"code":"task.already_done","detail":"task is already done","error":"AlreadyDone","status":409,"title":"Conflict","type":"about:blank"}
$ curl -s localhost:3000/tasks/t1
{"aggregate":"Task","id":"t1","state":{"completed_at_ms":1796312508398,"status":"Done","title":"Buy milk"},"version":2}
$ curl -s -i localhost:3000/tasks/nope
HTTP/1.1 404 Not Found
content-type: application/problem+json
content-length: 126
date: Thu, 03 Dec 2026 15:41:48 GMT

{"code":"triad.not_found","detail":"Task `nope` has never been written","status":404,"title":"Not Found","type":"about:blank"}
$ curl -s -X POST localhost:3000/tasks/t2/commands -d '{"Finish":{}}'
{"code":"triad.invalid_command","detail":"unknown variant `Finish`, expected one of `Create`, `Complete`, `Reopen` at line 1 column 9","hint":"Send one command as {\"<Name>\": {..fields}}; commands: Create, Complete, Reopen. Schemas: GET /model","status":400,"title":"Bad Request","type":"about:blank"}
```

Each status comes from the declaration: `task.already_done` was declared with `.http(409)`. The `error` member is the serialized domain error, so a client can read its fields (here a unit variant, so just its name). Unknown commands get a `triad.invalid_command` hint that lists the valid ones. `GET /model` returns the whole catalog.

The server uses `Ctx::new(now)` with the server clock and takes the actor from an `x-actor` header. That header is **not authenticated**. Do not expose this server publicly without putting authentication in front of it.

## Step 10 — persist to Postgres

`main` (shown in Step 9) already picks the store: with `DATABASE_URL` set it connects, runs the embedded, idempotent migrations and serves from Postgres.

Start a database (with `docker compose up postgres` from [examples/docker](../examples/docker), or any recent PostgreSQL; only 17 has been tested), then run:

```sh
DATABASE_URL=postgres://triad:change-me-local-only@localhost:5432/triad cargo run -q -p tasks-server
```

Create a task, stop the server, start it again, and `GET` the task: it is still there at the same version. That run was verified against PostgreSQL 17. `migrate()` creates the store tables. The ones this step uses are:

- `triad_states`: one row per task, because `Task` is state-stored;
- `triad_events`: the stream, for event-sourced aggregates;
- `triad_outbox`: every change, in the same transaction, for a relay;
- `triad_log`: a global ordered log (state-stored events are in it too).

It also creates `triad_checkpoints`, `triad_idempotency` and `triad_timers` for projections, idempotency keys and timers ([patterns.md](patterns.md)). The published 0.1.0 store created only events, states and the outbox. This repository's store is the longer list. The migration history is in [upgrading.md](upgrading.md#postgres).

## Step 11 — add a UI

This step is not part of the published 0.1.0 walk. `cargo triad new tasks --with web`, from a binary built in this repository, scaffolds the same `Task` aggregate with a server-rendered UI: Maud templates, forms that post commands, and a live page. The guide is [web.md](web.md). `examples/bank-web` is the reference account page. There is no separate `tasks-web` crate; the scaffold is the tasks UI.

Templates format values through domain types. A `Money` type with `Display` shows `$12.99`. Dividing cents in the template shows the wrong dollars. That rule is also in [AGENTS.md](../AGENTS.md).

`cargo triad dev` reruns the gate and restarts the web process. Debug builds reload the open page. `WebApp::assert_forms()` fails the test when a form field is not a field of the command.

## What you learned, and where to go next

- The domain is plain Rust: enums, a struct, two pure functions and a declaration.
- Scenarios are the tests **and** the documentation. The gate tells you what is missing.
- `app()` picks persistence. Adapter crates add HTTP and storage without touching the domain.

Next steps:

- [web.md](web.md): the server-rendered UI from Step 11.
- [testing.md](testing.md): scenario patterns, strict mode, invariants and Postgres tests.
- [infra.md](infra.md): the same service with an SQS outbox relay, S3, Docker and AWS (`bank-server`).
- [ai-agent-guide.md](ai-agent-guide.md): let an agent add the next command, for example `Rename`. That is a good exercise: add the variant, declare it, run `check`, and paste the stub.
