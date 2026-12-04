---
name: triad-aggregate
description: Use when writing or changing a triad-rs aggregate - adding a command, event or error, implementing `decide`/`evolve`, writing `declaration()` (CommandDecl/EventDecl/ErrorDecl with emits, errors, http, hint), invariants, `Ctx`, or registering an aggregate in `app()` with `Persistence::EventSourced` or `StateStored`.
---

# Writing an aggregate

Reference implementations:

- `examples/tasks/src/lib.rs` (state-stored, built in `docs/tutorial.md`);
- `examples/bank/src/account.rs` (event-sourced).

## Shape

```rust
use thiserror::Error;
use triad_core::prelude::*;   // Aggregate, Spec, Scenario, App, Ctx, Persistence, *Decl, Invariant,
                              // DomainError, Serialize, Deserialize, JsonSchema

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Task { pub status: Status, pub title: String, pub completed_at_ms: Option<i64> }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub enum TaskCommand { Create { title: String }, Complete, Reopen }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub enum TaskEvent { Created { title: String }, Completed { at_ms: i64 }, Reopened }

#[derive(Clone, Debug, PartialEq, Eq, Error, Serialize, JsonSchema)]
pub enum TaskError { #[error("task already exists")] AlreadyExists, /* … */ }

impl DomainError for TaskError {
    fn code(&self) -> &'static str { match self { Self::AlreadyExists => "task.already_exists", /* … */ } }
}
```

Required derives:

- **state:** `Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema`;
- **command and event enums:** the same set;
- **error:** `Error` (thiserror), `Serialize`, `JsonSchema`, and a `DomainError` impl.

Put doc comments on everything. They flow into the catalog and the schemas that agents read.

## `decide` and `evolve`

```rust
fn decide(&self, command: &TaskCommand, ctx: &Ctx) -> Result<Vec<TaskEvent>, TaskError> {
    match (self.status, command) {
        (Status::New, TaskCommand::Create { title }) => { /* validate */ Ok(vec![TaskEvent::Created { title: title.trim().to_owned() }]) }
        (_, TaskCommand::Create { .. }) => Err(TaskError::AlreadyExists),
        (Status::New, _) => Err(TaskError::NotCreated),
        (Status::Open, TaskCommand::Complete) => Ok(vec![TaskEvent::Completed { at_ms: ctx.now_ms }]),
        // … every (status, command) pair handled
    }
}
fn evolve(&mut self, event: &TaskEvent) { /* apply facts only; total; saturating arithmetic */ }
```

- `decide` is **pure**: no `SystemTime`, no `rand`, no I/O. Time comes from `ctx.now_ms`, the caller from `ctx.actor` (an `Option<String>`), and ids from the command or the edge.
- Model the lifecycle with an explicit `Status::New`, not with `Option`.
- `evolve` never validates and never panics.

## Declaration

```rust
fn declaration() -> Declaration {
    Declaration::new()
        .doc("A to-do task that can be completed and reopened.")
        .command(CommandDecl::new("Create").doc("…").emits(["Created"]).errors(["task.already_exists", "task.invalid_title"]))
        .event(EventDecl::new("Created").doc("…"))
        .error(ErrorDecl::new("task.already_exists").http(409).hint("Use a new id."))
}
```

- Names must equal the enum variant names: PascalCase, and the serde wire name.
- `emits` and `errors` must reference declared names.
- Error codes match `^[a-z][a-z0-9_]*\.[a-z][a-z0-9_]*$`, are unique per app, and may not start with `triad.`.
- The number of error enum variants should equal the number of declared codes. A mismatch is a warning (`error_declaration_mismatch`), so it fails strict mode.
- `.http(status)` is what `triad-http` returns; the default is 422. Write `.hint(..)` for the API caller.
- `EventDecl::version(n)` plus `upcast_from` / `upcast_renamed_from` is how a stored payload changes. `cargo triad check --against` the previous `triad.model.json` fails a rename, a removal, or a new required field unless the version increased and an upcaster reaches it. See `docs/upgrading.md`.

## Invariants

```rust
fn invariants() -> Vec<Invariant<Self>> {
    vec![Invariant::new("done_has_completion_time", "A task is done exactly when it has a completion time.",
        |t| (t.status == Status::Done) == t.completed_at_ms.is_some())]
}
```

They are checked after every event in scenarios, on replay (`replay_checked`), and by the runtime before it saves.

Optionally, `fn state_schema() -> Option<serde_json::Value> { Some(triad_core::schema_for::<Self>()) }` publishes the state schema in the catalog.

## Register

```rust
pub fn app() -> App {
    App::new("tasks").runner("cargo run -q -p tasks-triad --").aggregate::<Task>(Persistence::StateStored)
}
```

Also add `impl Spec for Task` (see `triad-scenarios`).

## After editing

```sh
cargo triad check --json --strict   # read violations[].kind / stub
TRIAD_UPDATE=1 cargo test -q -p <app> --test snapshot   # if the model changed on purpose
# triad-rs repository: scripts/check.sh must print ALL CHECKS PASSED
# standalone project: cargo test && cargo triad check --strict
```

`command_not_declared` and `event_not_declared` come with a stub to paste into `declaration()`.
