# CQRS and read models: triad-rs next to Marten, Wolverine and Axon

This page answers issue #4: how triad-rs handles the write side, the read side and the messaging around them, and which ideas from Marten, Wolverine (.NET) and Axon Framework / Axon Server (JVM) it already has, should copy, should adapt, or should skip. The status column is checked against the code on 2026-12-04. Sections 3.1–3.3 are built, with the differences named there (`Lifecycle::Inline` is still refused). Sections 3.4–3.7 are still design only. [status.md](status.md) is what exists.

Status legend: **has it** (works today, tested), **partial** (exists in a smaller form; the gap is named), **missing**.

## 1. Concept by concept

### Write side and event store

| Concept | Where it comes from | triad-rs | Where in the code |
|---|---|---|---|
| Event store on Postgres JSONB, start/append a stream | Marten | **has it**. `triad_events (aggregate, stream_id, version)`, JSONB payloads, schema version and metadata per event | `crates/triad-store-postgres`, `Store::append_events` |
| Optimistic concurrency with an expected version | Marten, Axon | **has it**. Every write checks the loaded version; callers can pin one (`x-expected-version`, `ExecuteOptions::at_version`); `retrying` re-runs a raced command | `Runtime::execute_with`, `triad-http` |
| Aggregate rebuilt on demand (`AggregateStreamAsync`, "live" aggregation) | Marten, Axon | **has it**. `Runtime::load` folds the stream; `with_state_cache` reads only new events for a cached stream | `crates/triad-runtime/src/runtime.rs`, `cache.rs` |
| State-stored aggregates | Axon (state-stored), Marten documents | **has it**. `Persistence::StateStored`, same domain code | `App::aggregate` |
| Global, ordered event log for subscribers | Marten (`mt_events.seq_id`), Axon (tracking tokens) | **has it**. `triad_log` with a position, read with `read_all`. A reader stops at a missing position and skips it only once no open transaction could fill it, so a late commit is not lost and writers do not take a global lock | `Store::read_all` |
| Schema migrations of the store itself | Marten | **has it**. Embedded, idempotent, recorded in `triad_schema_migrations` | `PostgresStore::migrate` |
| Event upcasting | Axon, Marten | **has it**. `EventDecl::version(n).upcast_from(n-1, f)`, applied on load; `check --against` refuses a breaking change without an upcaster chain | `triad-core::evolution`, [patterns.md](patterns.md#event-evolution) |
| Snapshots | Marten, Axon | **partial**. In-memory state cache per process. No persisted snapshot | `Runtime::with_state_cache` |
| Dynamic Consistency Boundaries (one decision over events selected by tags, not one stream) | Axon Framework 5 | **missing**. One decision = one aggregate stream. Set rules are modelled as their own aggregate ([patterns.md](patterns.md#commands-that-need-data-from-elsewhere)) | — |
| Three message types: commands, events, queries | Axon | **has it**. Commands, events and queries are declared and checked. There is no query bus: a query is a `QueryDecl` you call, or mount with `Api::query` | `QueryDecl` |

### Read side

| Concept | Where it comes from | triad-rs | Where in the code |
|---|---|---|---|
| Async projections run by a daemon, with checkpoints | Marten async daemon, Axon tracking processors | **has it**. `ProjectionRunner` holds one advisory lock per projection across processes, commits rows with the checkpoint, sets a failing event aside, wakes on `Store::changes`, and records each batch in a `triad.projection` span. Leftover versions are listed on `GET /_triad/projections`. `project()` remains for a fold that is not a declared row | `crates/triad-runtime/src/projection.rs` |
| Rebuild / replay a projection | Marten rebuild, Axon `resetTokens` | **has it**. Way 2 (bump `VERSION`) rebuilds beside the old rows and switches when caught up. Way 1 replays in place after a table change and is off unless opted in | `ProjectionRunner` |
| Inline projections (same transaction as the events) | Marten | **missing**. `Lifecycle::Inline` is refused at registration. The fold is not inside the append transaction. A fold after that commit can report an error for a command that already took effect, and the gap-tolerant log makes a correct inline checkpoint a second write protocol | `App::projection` |
| Live projections (fold on demand, nothing stored) | Marten | **has it**. `Lifecycle::OnRequest` folds the log when a query runs and returns a fold error instead of dropping the row. A live query (`QueryDecl::live`) re-runs on `Store::changes` and pushes the answer over SSE. The fold stops after 10000 events | `Projection`, `triad-web` |
| Declared read models and queries (`@QueryHandler`, Marten documents) | Axon, Marten | **has it**. A projection and a `QueryDecl` are in the catalog and have scenarios. HTTP exposure is a separate `Api::query` / `query_route` (authorize and parameter scope). `describe --openapi` lists declared queries; the server document lists mounted ones. No query bus. A live query pushes updates over SSE; the wake is not a delta | `QueryDecl`, `triad-http`, `triad-web` |
| Time travel (state as of a version or time) | Axon, Marten (`AggregateStreamAsync(version:)`) | **missing** as an API; the data is there (`load_enriched` returns every event with its version) | — |

### Messaging

| Concept | Where it comes from | triad-rs | Where in the code |
|---|---|---|---|
| Transactional outbox | Wolverine + Marten | **has it**. Outbox rows are written in the same transaction; `pending_outbox` claims with a lease (`SKIP LOCKED`); `prune_published_outbox` for retention | `triad-store-postgres` |
| Durable inbox (dedupe incoming messages) | Wolverine | **partial**. Idempotency keys are stored with the commit and replay the committed result, which is an inbox for commands. There is no consumer-side inbox for events arriving from a broker | `ExecuteOptions::idempotent` |
| Process managers / sagas | Wolverine `Saga`, Axon `@Saga` | **partial**. `Policy::react` turns a source aggregate's events into `Intent`s (commands) and `drive_policy` runs it with a checkpoint. A policy is stateless; state lives in an aggregate the policy commands (see `examples/dunning`). No correlation-keyed saga store | `crates/triad-runtime/src/policy.rs`, `follow.rs` |
| Scheduled / delayed messages, deadlines | Wolverine, Axon `DeadlineManager` | **has it**. Durable timers on the caller's clock: `schedule`, `fire_due` | `follow.rs` |
| Cascading messages (a handler's return values are sent on) | Wolverine | **partial**, by design through the log: events from one command are what policies react to | — |
| Convention-based handlers (no interfaces) | Wolverine | **skipped on purpose**. Explicit traits plus a declaration are what make the gate and the catalog possible | — |
| Broker integrations (Rabbit, Kafka, SQS, ...) | Wolverine, Axon Server | **partial**. A reference SQS relay in `examples/bank-server`. No broker abstraction | — |
| Central event store / router server | Axon Server | **skipped on purpose**. Postgres is the event store and the log | — |

## 2. What exists after the last branch, exactly

Declared projections, the runner, queries and live queries are in [status.md](status.md) and [patterns.md](patterns.md). `Lifecycle::Inline` is not one of them. The bullets below are the older `project` / policy / timer behavior, which is still in the runtime.

- **Projection runner.** `project` is a single-step function: read up to `batch` records after the checkpoint, call `apply` for each, write the checkpoint. `apply` is synchronous and infallible (`FnMut(&LogRecord)`), so a projection that writes to a database must buffer and write before the next step, or use `fold_log` and write the result itself. Restart-safe and at-least-once: a crash between `apply` and the checkpoint re-applies the batch. Writers do not take a global log lock. A reader stops at a missing position and skips it only once Postgres can prove no open transaction could fill it.
- **Policies.** A `Policy` names its source aggregate (`type Source`) and implements `react(&event, &PolicyContext) -> Vec<Intent>` with the decoded event and its metadata, stream id, event id and position. `drive_policy` reads the log after the policy's checkpoint, calls `react` for the source aggregate's events, hands each intent to your `dispatch` callback, and writes the checkpoint after every record that produced an intent (and once at the end of the page). Events are upcast before `react` sees them; a `project` callback gets the same with `decode_record::<A>`. A failing dispatch stops the drive at that record (`DriveError::Dispatch`), so the record is retried next time. Dedupe is your job: pass the source `event_id` as the idempotency key when a duplicate command would do harm (`crates/triad-runtime/tests/dunning.rs` does).
- **Idempotency.** Successes only; keys do not expire; a domain error is not cached.
- **Timers.** `schedule` stores a timer with an id and `due_ms` (an existing id is ignored); `fire_due(now_ms)` hands due timers to a callback and completes each one after the callback succeeds. At-least-once.

## 3. Proposed APIs for the gaps (design only)

Each proposal keeps the triad-rs rules: declared up front, visible in the catalog, scenario-testable without IO, and checked by the gate.

### 3.1 Projections as declared, pure folds (inline, async, live)

Built in this repository, unreleased (0.2.0), as `Projection` with `Lifecycle::Background` and `Lifecycle::OnRequest`. `Lifecycle::Inline` is refused at registration. The sample below still says `Inline`, `Async` and `Live`. Those names did not ship. Use `Background` and `OnRequest`. See [patterns.md](patterns.md).

```rust
/// One row per key, folded from events. Pure, like `evolve`.
impl Projection for AccountBalance {
    const NAME: &'static str = "AccountBalance";
    type Key = String;                       // usually the stream id
    fn key(record: &LogRecord) -> Option<String>;              // which row an event touches
    fn apply(row: Option<Self>, event: &LogRecord) -> Option<Self>; // None deletes the row
    fn scenarios() -> Vec<ProjectionScenario<Self>>;           // given events, then rows
}

App::new("bank")
    .aggregate::<Account>(Persistence::EventSourced)
    .projection::<AccountBalance>(Lifecycle::Inline)   // or Async, or Live
```

- **Inline**: rows are written in the write transaction, next to the log insert (Marten's inline). Strongly consistent; adds work to every command, so it is opt-in per projection.
- **Async**: the daemon below applies the same fold.
- **Live**: the fold runs over `read_all` (or one stream) on request; nothing is stored.
- Storage: one table `triad_projections (name, key, doc JSONB, position)`, or a user table through a `ProjectionSink` trait for real SQL read models.
- The gate: a projection whose events never appear in its scenarios is a warning, like an event without a scenario.

### 3.2 A projection daemon

Built as `ProjectionRunner`: one advisory lock per projection, checkpoint in the same transaction as the rows, set-aside, wake on `Store::changes`, way-2 rebuild beside the old rows. Each batch is a `triad.projection` span. `GET /_triad/projections` lists position, lag and leftover versions. The sketch's `Daemon` name was not used.

```rust
Daemon::new(store)
    .projection::<AccountBalance>()
    .policy(DunningPolicy, |intent| runtime.dispatch(intent))
    .run(shutdown).await
```

One task per projection or policy, a Postgres advisory lock per name so only one replica runs each (leader per projection), backoff on errors, lag exposed as a metric (`head - checkpoint`) and on `/_triad`. Rebuild becomes `Daemon::rebuild::<P>()`: write into a shadow table, catch up, swap (blue/green), instead of clearing the live table.

### 3.3 Queries next to commands

Built as `QueryDecl`. The gate requires a scenario. HTTP mounting is explicit (`Api::query`), not automatic. `QueryDecl::live` is the subscription: triad-web re-runs the query on a store wake and pushes SSE. There is still no query bus.

```rust
Declaration::new()
    .query(QueryDecl::new("Balance").reads::<AccountBalance>().doc("Balance and overdraft"))
```

A query names the projection it reads and its parameters. The catalog lists it, `triad-http` mounts `GET /accounts/{id}/balance`, OpenAPI documents it, and the gate asks for a scenario ("given these events, the query returns..."). This gives Axon's three message types without a query bus.

### 3.4 Snapshots keyed by the model

```rust
.aggregate::<Account>(Persistence::EventSourced.snapshot_every(200))
```

`triad_snapshots (aggregate, stream_id, version, state JSONB, state_schema_hash)`. A snapshot is used only if its hash matches the current state schema, so changing the state type invalidates it instead of loading a wrong shape. It is written after a command crosses the threshold (outside the command's transaction; it is only a cache). The in-memory cache stays in front of it.

### 3.5 Inbox for events from other systems

```rust
runtime.execute_with::<Account>(&id, &cmd, &ctx, ExecuteOptions::idempotent(message.id))
```

This already works for commands. The proposal is to name it the inbox in the docs, add expiry (`triad_idempotency.created_at` plus a prune like the outbox's), and add a `triad-relay` crate with a `Sink` trait so the SQS relay in `bank-server` becomes reusable (SNS, Kafka and NATS as later sinks).

### 3.6 Process managers with state

Keep policies stateless and model the process as an aggregate fed by events, as `examples/dunning` does, and make it first class:

```rust
App::new("billing")
    .aggregate::<Dunning>(Persistence::StateStored)
    .process::<Dunning>(|record| /* which Dunning instance an event belongs to */)
```

The process's `decide` receives events as commands (`On<PaymentFailed>`), its own declaration and scenarios apply, and its intents are its events. That is Axon's saga (association by key) built from parts that are already checked.

### 3.7 Time travel

Built: `Runtime::load_at::<A>(&id, version)`, `Runtime::state_at` for an aggregate known by name, and a version slider on the `/_triad` stream view (`?at=N` on `/_triad/x`). It replays the stream's prefix through the same upcasters and `evolve`; nothing new is stored.

## 4. Roadmap: copy, adapt, skip

| Decision | Items |
|---|---|
| **Copy as-is** | Marten's three projection lifecycles (inline, async, live); a daemon that owns checkpoints, one leader per projection, and blue/green rebuilds; Wolverine's inbox semantics (dedupe by message id inside the commit) and outbox retention; Axon's replay by resetting a token. |
| **Adapt** | Queries as declarations rather than a query bus; sagas as event-fed aggregates rather than a separate saga store; snapshots keyed by the state schema hash; scheduled messages through the timers that exist; the high-water-mark problem: commit-ordered positions under a global lock (done in 0.2.0) turned out to cap writes at about 2,400 per second in the benchmark, so [ADR 0002](adr/0002-ordered-log-without-a-global-lock.md) replaces the lock with Marten's current approach (skip a gap only once no running transaction could fill it). |
| **Skip, deliberately** | Convention-based handler discovery (explicit traits are what the gate checks); a central server like Axon Server (Postgres is enough at this scale); a broker zoo before one `Sink` trait has two real users; Dynamic Consistency Boundaries for now (a large change to the consistency model; revisit after queries and projections, with a concrete use case). |

[ADR 0003](adr/0003-the-read-side.md) turns 3.1 to 3.3 into a proposal, with what we learned from Marten's and Axon's current designs.

Suggested order: 3.1 and 3.2 (projections and the daemon, which need each other), then 3.3 (queries, which need projections), then 3.4 and 3.5, then 3.6 and 3.7.

## 5. Follow-up issues

1–3 were opened and built: declared projections and the runner (#21, #22), changing a projection (#23), declared queries (#24), live queries (#25). `Lifecycle::Inline` is the part of 3.1 that was not built. 7 is built (#13). 4–6 are not built:

4. Persistent snapshots keyed by the state schema hash (3.4).
5. Inbox naming, idempotency-key expiry, and a `triad-relay` crate with a `Sink` trait (3.5).
6. First-class process managers (3.6).
7. Built: `Runtime::load_at` and time travel in the dev dashboard (3.7).
