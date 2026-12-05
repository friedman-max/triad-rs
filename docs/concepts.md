# Concepts

This page explains the ideas behind triad-rs. Every section is marked **Works today**, **Written, not yet run**, or **Planned** (see [status.md](status.md)). For hands-on learning, start with the [quickstart](quickstart.md) and then the [tutorial](tutorial.md).

## The one-sentence version

You write a domain model **once** as ordinary Rust: an aggregate with `decide` and `evolve`, a declaration, and scenarios. triad-rs turns that model into a **test suite**, a **coverage gate**, a **machine-readable catalog** for humans and AI agents, and (through adapter crates) a running **HTTP service** with persistence.

```text
           your domain crate (pure, synchronous)
   ┌──────────────────────────────────────────────┐
   │ Aggregate: decide / evolve / declaration     │
   │ Spec: scenarios (given / when / then)        │
   │ app(): the registry                          │
   └──────────────────────────────────────────────┘
        │ check (tests)   │ catalog (JSON)      │ Runtime + Store + HTTP (adapters)
        ▼                 ▼                     ▼
  scenarios + gate   describe / query     bank-server, tasks-server
```

## Aggregate: `decide` and `evolve` — works today

An **aggregate** is a consistency boundary: one bank account, one task. Its state is a plain struct. Two functions define its behaviour:

- `decide(&self, command, ctx) -> Result<Vec<Event>, Error>` looks at the current state and a command, then either **rejects** the command with a domain error or **accepts** it by returning events. It has no clock, no randomness and no I/O. Anything non-deterministic arrives in `ctx` (`ctx.now_ms`, `ctx.actor`) or in the command.
- `evolve(&mut self, event)` applies one event to the state. It must be **total**: it never fails and never panics, so use saturating arithmetic. Replaying the events always rebuilds the same state.

`initial()` is the state before any event. Model the lifecycle explicitly, for example with `Status::New` rather than `Option<Self>`.

Commands, events and errors are **enums** in serde's default external tagging, so `{"Deposit":{"amount_cents":500}}` is a command and `"Complete"` is a unit command. The variant name is the wire name everywhere: in the catalog, in HTTP bodies and in the event store. The prelude re-exports the `Serialize`, `Deserialize` and `JsonSchema` derives; the crate that uses them must depend on `serde` and `schemars` directly, because the macros expand to paths in that crate.

## Declaration: what the aggregate promises — works today

`declaration()` lists, by name:

- each command with its doc, the events it may **emit** and the error codes it may **return**;
- each event;
- each error code (`area.snake_case`, unique per app), with an optional HTTP status and a hint for the caller.

The declaration is the public contract. The gate checks that it matches the enums. At runtime, the [runtime](#runtime-store-and-http--works-today) refuses to save anything that is not declared: if `Withdraw` ever emits an undeclared event, nothing is stored and the caller gets `triad.undeclared_behaviour`.

## Invariants — works today

`invariants()` returns named predicates over the state, such as "balance never drops below minus the overdraft". They are checked:

- after every event in every scenario;
- by `replay_checked` when history is loaded, so a corrupt history is reported instead of silently folded;
- by the runtime on the resulting state, before it saves anything.

## Scenarios (`Spec`) — works today

A **scenario** is an executable example and the main way you test:

```rust
Self::scenario("Withdrawal beyond the overdraft is rejected")
    .given([opened(100)])                         // past events
    .when(AccountCommand::Withdraw { amount_cents: nz(101) })
    .then_error("account.insufficient_funds")     // the outcome
```

- `given` sets up the history. `when` runs a command. Every `when` needs an **outcome**: `then_events([...])`, `then_no_events()` or `then_error("code")`.
- `then_state(...)` and `then_state_eq(...)` are extra checks on the resulting state.
- `.at(ms)` and `.as_actor(..)` set the `Ctx` for the following `when` steps.
- You can chain several `when` steps in one scenario (a lifecycle).

Scenarios are data, so the catalog lists them and `query scenarios_for` returns them as JSON. The `then_state` closures are an exception: only their label is listed. Details are in [testing.md](testing.md).

## The registry (`App`) — works today

```rust
pub fn app() -> App {
    App::new("bank")
        .runner("cargo run -q -p bank-triad --")
        .aggregate::<Account>(Persistence::EventSourced)
}
```

`app()` is the map of the system. It is the first function a person or an agent should read. **Persistence is chosen here**, not inside the domain:

- `EventSourced`: events are the source of truth, and state is rebuilt by replaying them.
- `StateStored`: the state row is the source of truth, and events still go to the outbox.

The domain code is the same either way.

## The gate (`check`) — works today

`check` executes every scenario and enforces the rules. Among them:

- every command has a scenario;
- enums and declaration match;
- error codes are valid and unique;
- no `TODO` stub scenario names remain;
- in **strict** mode, every declared error and event is actually exercised.

When something is missing, it prints a copy-pasteable **stub**. It runs:

- as a test: `triad_core::assert_passes(&app())` is strict;
- from the CLI: `check` is lenient, `check --strict` is strict.

See [cli.md](cli.md) for real output.

## The catalog — works today

`app().catalog()` (or `describe --json`) produces one JSON document with:

- aggregates, commands, events and errors, with docs;
- declared emits and errors;
- invariants;
- scenario names per command;
- coverage;
- JSON Schemas for commands, events, errors and state;
- a `model_hash`.

It is deterministic. A location-free copy is committed as `triad.model.json` and compared in a snapshot test, so model changes show up in code review. The format is shared in spirit with [TriadJS](https://github.com/justhamade/triadjs) (see DESIGN §6).

## Runtime, store and HTTP — works today

These live in **adapter crates**, outside the pure core. Adapter crates are marked `[package.metadata.triad] role = "adapter"`, and the denylist in `scripts/check.sh` skips them.

- **`triad-runtime`**: `Runtime::new(&app(), store)` then `execute::<A>(&id, &command, &ctx)`. It loads (replaying or reading the state row), calls `decide`, verifies the result against the declaration and the invariants, and saves with **optimistic concurrency**. The events and an **outbox** row are written atomically.
- **`Store` port**: `MemoryStore` is built in. `triad-store-postgres` provides `PostgresStore` with embedded migrations. The tables are `triad_events`, `triad_states`, `triad_outbox`, `triad_log`, `triad_checkpoints`, `triad_idempotency` and `triad_timers`. The published 0.1.0 store had the first three only.
- **`triad-http`**: `Api::new(runtime).aggregate::<Account>().build()` gives `POST /accounts/{id}/commands`, `GET /accounts/{id}`, `GET /model` and `GET /openapi.json`; `.dev_dashboard()` adds a local dashboard at `/_triad`. The lower-level `aggregate_routes::<A, S>("/accounts")` and `model_routes()` are what `Api` is built from, and `AggregateRoute` adds `authorize` / `map_id` hooks.
- **Observability**: every command runs in a `triad.command` [tracing](https://docs.rs/tracing) span with `aggregate`, `id`, `command`, `correlation_id`, `version`, `events`, `outcome` and `elapsed_us`. Infrastructure failures are logged at `warn`; domain rejections are ordinary outcomes. Install any `tracing` subscriber (JSON logs, OpenTelemetry) to see them.
- **State cache**: `Runtime::with_state_cache(capacity)` keeps recently used event-sourced states in memory, so the next command on a stream reads only the events written since (`Store::load_enriched_after`). It is safe with several replicas: a stale entry only means more events to read, and optimistic concurrency still rejects a write based on an old version. Without it, every command replays the whole stream. Persistent snapshots are **planned**. Errors are `application/problem+json` with the code, the **declared HTTP status**, the hint and the serialized domain error (`error`).

`triad.*` codes are reserved for the framework:

| Code | HTTP | Meaning |
|---|---|---|
| `triad.invalid_id` | 400 | Path id does not parse as `A::Id` |
| `triad.invalid_command` | 400 | Body is not one of the commands (hint lists them) |
| `triad.not_found` | 404 | `GET` on an id never written |
| `triad.conflict` | 409 | Someone else wrote first; reload and retry |
| `triad.store_unavailable` | 503 | Database (or, in bank-server, S3) error |
| `triad.undeclared_behaviour` | 500 | `decide` did something the declaration does not allow (bug) |
| `triad.invariant_violated` | 500 | New events would break an invariant (bug) |
| `triad.corrupt` | 500 | Stored data no longer deserializes or replays (bug or bad migration) |
| `triad.unregistered` | 500 | Aggregate not in `app()` (wiring bug) |

## Purity boundary — works today

Domain crates (`bank`, `ledger`, `tasks`) may not depend on tokio, async crates, sqlx, axum, hyper, tower, reqwest, clap or `triad-cli`. `scripts/check.sh` fails the build if they do, and **fail-closed**: a new crate counts as a domain crate until it is marked as an adapter. This keeps `decide` and `evolve` testable in microseconds and portable to simulation.

## Outbox and delivery — works today (SQS only)

Every saved change writes outbox rows in the same database transaction. A relay in `bank-server` publishes pending rows to SQS and marks them published. Delivery is **at-least-once**.

Dedupe with care. `outbox_id` is unique within one database (Postgres `BIGSERIAL`) or one process (`MemoryStore` starts again at 1). After a restart, a rebuilt database, or two environments sharing a queue, the same id can name a different event. For an event-sourced aggregate, `(aggregate, stream_id, version)` is unique per event and is a safer key across restarts. Every stored event also has a UUIDv7 `event_id`. `read_all` returns it on each `LogRecord`.

Postgres claims rows with a short lease, so several relays can run at once. A lease can expire mid-batch, so two relays may still send the same row. SQS standard queues do not preserve order. Consumers should order event-sourced messages by `version`.

A broker abstraction, and SNS, Kafka or NATS, are **planned** (M2b).

## Planned concepts (not built)

These are described in [DESIGN.md](../design/DESIGN.md); none of them exists yet:

- `#[derive(Model)]` to generate the whole declaration (`#[derive(Variants)]` and `#[derive(DomainError)]` already remove the repeated names);
- property tests;
- deterministic simulation;
- a dev loop that also brings up Postgres and the AWS emulators (`cargo triad dev` reruns the gate and restarts your server in this tree; the command is unreleased, 0.2.0);
- AsyncAPI generation (`describe --openapi` and `GET /openapi.json` exist in this tree and are unreleased, 0.2.0);
- persistent snapshots;
- IaC generated from the model.
