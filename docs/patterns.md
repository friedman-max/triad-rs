# Patterns the framework supports

These are the ways to build the pieces a service needs beyond one command on one aggregate.
Each one is either a small API that exists today or a pattern you write yourself.
Anything not listed here is still planned; see [status.md](status.md).

Choosing the model (event storming, the glossary, which aggregate) is [discovery.md](discovery.md). This page starts after that choice. Declared projections and queries are in this repository and are unreleased (0.2.0): not on crates.io. `Lifecycle::Inline` is refused. The older `project()` loop is still here for a fold that is not a declared row.

## Several apps, one database

One bounded context is one [`App`](https://docs.rs/triad-rs-core/latest/triad_core/struct.App.html)
and one `Runtime`. A service that hosts several contexts constructs one runtime per app and
shares the store:

```rust
let store = Arc::new(MemoryStore::new()); // or PostgresStore, which is already Clone
let accounts = Runtime::new(&accounts::app(), Arc::clone(&store));
let billing = Runtime::new(&billing::app(), Arc::clone(&store));
```

`Arc<S>` implements `Store` when `S` does. Both runtimes write the same `triad_events`,
`triad_states`, `triad_outbox` and `triad_log` tables. `cargo triad check` in a workspace with
more than one model binary needs `-p <package>`. `--workspace` is unreleased (0.2.0). Without
`cargo-triad` installed, `cargo run -q -p <package> -- check` is the same command.

## Event evolution

Stored events are immutable. `cargo triad check --against triad.model.json` compares the code's
catalog with that file. The flag is unreleased (0.2.0); it is not on the crates.io 0.1.0 CLI.
In this repository the snapshot test runs the same comparison. The check fails when:

- an event variant that was in the file is gone, or
- an event gains a required field or changes a field's JSON type,

unless `EventDecl::version` moved forward and an upcaster chain reaches the new version from
the previously released one. A `#[serde(default)]` (the field is absent from the schema's
`required` list) is the other safe change and needs no version bump.

```rust
fn add_discount(mut value: Value) -> Result<Value, String> {
    let body = value.get_mut("TrialStarted").and_then(Value::as_object_mut)
        .ok_or("expected TrialStarted")?;
    body.entry("discount_pct").or_insert(json!(0));
    Ok(value)
}

EventDecl::new("TrialStarted").version(2).upcast_from(1, add_discount)
```

`upcast_from(1, f)` rewrites a payload stored at schema version 1 into version 2. The function
sees the full externally tagged JSON (`{"TrialStarted": {..}}`) and must return that shape.
A rename uses `upcast_renamed_from("Activated", 1, f)` on the new event; `f` returns JSON tagged
with the new name. Keep every historical step: rows written at version 1 stay at version 1.

The runtime applies the chain while loading and stores new events at the declared version.
A panic or a payload that still will not deserialize becomes `triad.corrupt` and nothing is
saved. State-stored rows are the current state, not a log. The same check flags a new required
field on `state_schema()`; the fix is `#[serde(default)]`, or a data migration plus
`TRIAD_ACCEPT_BREAKING=1` when regenerating the snapshot.

## Projections

A projection is a pure fold, like `evolve`: given an event, it updates one row. It does no IO
and reads no clock. Register it on the app and choose when the row is updated.

| Mode | When the row is updated |
|---|---|
| `Lifecycle::Inline` | Not in this release. Registering it is an error. See below |
| `Lifecycle::Background` | Shortly after, by the projection runner |
| `Lifecycle::OnRequest` | When a query runs, from the events; nothing is stored |

```rust
impl Projection for AccountBalance {
    const NAME: &'static str = "AccountBalance";
    fn reads() -> &'static [&'static str] {
        &["Account.Opened", "Account.Deposited", "Account.Withdrawn"]
    }
    fn key(record: &RecordedEvent) -> Option<String> {
        (record.aggregate == "Account").then(|| record.stream_id.clone())
    }
    fn apply(row: Option<Self>, record: &RecordedEvent) -> Result<Option<Self>, String> {
        // Ok(None) deletes the row. Err sets that stream aside.
    }
    fn scenarios() -> Vec<ProjectionScenario<Self>> { /* given events, then the row */ }
}

App::new("bank")
    .projection::<AccountBalance>(Lifecycle::Background);
```

The default storage is one shared JSON table, `triad_projection_rows`, created by `migrate()`.
`fn storage() -> ProjectionStorage::Table { name: "account_balances" }` asks for a table with one
column per field of the row. triad-rs creates it the first time the projection runs.

Events are upcast before `apply` sees them. A scenario is `given` events then `then_row`,
`then_absent`, or `then_error`, and `cargo triad check` runs it with no database. A projection
with no scenario fails the gate. An event in `reads` that no scenario gives is a warning.

`Lifecycle::Inline` is refused when you register the projection. A fold that shared the
command's transaction would have to run inside the append the store already commits. This
release does not change that append, so an inline fold that failed after the commit would
report an error for a command that had already taken effect, and a retry without an
idempotency key would apply it again. Use `Lifecycle::Background`. The variant stays in the
enum so a later release can add the shared transaction without a breaking rename.

`examples/bank` declares `AccountBalance` as a background projection. The older
`project(store, name, batch, apply)` loop is still there for a fold that is not a declared
row. It reads `read_all`, which is also what the runner reads, and it still checkpoints in
`triad_checkpoints`. Payloads in the log are stored as written; `decode_record::<A>` runs the
upcasters for that loop.

## The projection runner

`ProjectionRunner::new(&app(), store)` keeps every background projection up to date. Call
`catch_up` once, or `run` until shutdown. It wakes on `Store::changes` and polls every 2 seconds
when a notification is missed.

One process runs each projection. On Postgres that is a session advisory lock per projection,
taken before the runner creates or changes a table and before it replays, and released at the
end of that pass. The lock is `pg_try_advisory_lock(int, int)` on a connection taken out of the
pool for the pass, so a pass needs one free connection and does not keep it for the life of the
process. The two integers are an FNV-1a hash of the projection name and version, in the two-int
lock namespace, separate from the single-bigint locks used for `migrate` and the log. The first
checkpoint row is inserted with `ON CONFLICT DO NOTHING`, so a replica that starts late cannot
rewind a checkpoint another replica has already advanced. When the holder stops, or its backend
dies, Postgres releases the lock and another server's runner takes it. PgBouncer in transaction
mode cannot hold a session advisory lock: point the runner at a direct connection, or at
PgBouncer in session mode. `MemoryStore` uses the same rule with an in-process flag.

The rows and the checkpoint commit in one transaction. A compare-and-set that loses rolls that
transaction back, so a raced batch writes nothing. A crash rolls both back, so the event is
applied once. An event whose `apply` returns `Err` (or panics) is set aside for that stream;
later events of that stream wait behind it, and every other stream continues.
`list_set_aside`, `retry_set_aside` and `drop_set_aside` are the operations. Dropping the failed
event does not delete the row already stored for that key. Set-aside is per stream, and a fold
that is not commutative across streams is only correct when `key` is the stream id. The dev
dashboard at `/_triad` shows the position, the lag, the holder and the set-aside events.

In-place table changes are off unless you opt in. `TRIAD_PROJECTION_AUTO_MIGRATE=1` (or
`ProjectionRunner::auto_migrate(true)`) allows new columns and casts Postgres accepts.
`allow_drop_columns(true)` is also required before a column is dropped or recreated. Unset, the
variable leaves the table alone and the runner refuses to start that projection.
`bank-server` starts one runner per process and reads the variable. The runner reads the log
through `read_all`. An empty page is not the head while that read is stopped on an open gap:
the pass waits, then continues when the gap is filled or skipped. An on-request query does the
same before it folds the log.

## Changing a projection

Two ways, and `cargo triad check --against triad.model.json` says which one will run.

**Way 1, same version.** You change the row type and leave `VERSION` at 1. This does not run
unless automatic changes are on. For a projection with its own table, triad-rs compares the
columns with `information_schema` and, when allowed, alters the table it created: a new field
adds a column, a removed field drops one only when column drops are also on, and a type change
uses `ALTER COLUMN ... TYPE ... USING` when Postgres can cast. A cast Postgres rejects
(`22xxx` or `42846`) drops and recreates the column only when drops are on; any other SQL
error stops the change. A rename looks like a drop plus an add; a diff cannot tell them apart.
Then the log is replayed so every row is rewritten. The shared JSON table needs no `ALTER`,
only the replay. While the replay runs, some rows have the new shape.

triad-rs never alters a table it did not create. A table it creates is marked with the comment
`triad-projection`. A name starting with `triad_` is refused at registration and again when
the table is prepared, so a projection cannot collapse `triad_events`. Identifiers are quoted,
so a column named `order` is legal.

**Way 2, bump `const VERSION`.** triad-rs builds the new version beside the old one (a new
table, or a new set of rows in the JSON table), replays from the start into that version, and
switches reads only when it has caught up. The raw rows of the active version stay readable.
A declared query does not decode the old JSON as the new row type: `GET` returns
`503 triad.projection_rebuilding` until the new version is the one reads use, then the new
shape. The old table is left for you to drop. `ProjectionRunner::stale_versions` lists the
versions still stored.

With way 1 left off (the default, unless `TRIAD_PROJECTION_AUTO_MIGRATE=1`), `check --against`
prints the SQL it would run and says the projection will not start. `--no-auto-migrate` forces
that message even when the variable is set. The runner refuses to start until the table matches
or you bump `VERSION`.

## Queries

A query names the projection it reads, its parameters, and a pure function from the rows to a
result. Register it on the aggregate's declaration (or with `App::query`).

```rust
Declaration::new().query(
    QueryDecl::new("Balance")
        .reads::<AccountBalance>()
        .param("id")
        .by_key("id")
        .route("/accounts/{id}/balance")
        .select(|rows, params| { /* the row, or QueryError::NotFound */ })
        .scenario(/* given events, then the result */),
);
```

The declaration is in the catalog and the gate whether or not HTTP serves it. `describe
--openapi` documents every declared query. `Api::build` does not mount one until you call
`Api::query("Balance")` or `Api::query_route`. `QueryRoute::authorize` rejects a request, and
`QueryRoute::scope` rewrites parameters (a tenant-scoped id, the same job as
`AggregateRoute::map_id` for commands). The server's `/openapi.json` lists only the queries
that were mounted. The dev dashboard has a form for each declared query, and a parameter that
is an id is a picker of streams or projection rows.

Give a parameter a type so the catalog, OpenAPI and the dashboard know it, instead of guessing
from its name: `.param_type::<u32>("page")` (its JSON Schema; the dashboard shows a number box,
or a choice for a unit enum), `.param_id_of("customer", "Customer")` (a picker of that
aggregate's streams; `check` refuses an aggregate the app does not register) and
`.param_doc("page", "1-based page")`. The block `query::<R>(..)` has the same three methods.
The value still reaches `select` as a JSON string. The gate fails a
query that has no scenario. The scenario folds the events through the projection and runs the
function, with no database.

`.by_key("id")` reads that one row with `projection_row` instead of loading the table. An
on-request query that cannot fold an event returns the error. It does not drop the row and
continue, and it stops after 10000 events. There is no query bus: `Runtime::query` and the
HTTP route call the function directly.

`QueryDecl::live()` marks a query that a page can subscribe to. The route is `GET {route}/live`.
It exists only after `WebApp::live_query` or `live_query_rendered`. triad-web re-runs the query
when `Store::changes` fires and pushes the answer over SSE. The wake is not a row, so a missed
wake still ends on the current answer. This is unreleased (0.2.0). See [web.md](web.md#live-queries).

Each projection batch is a `triad.projection` tracing span. `ProjectionRunner::stale_versions`
lists versions left behind after a rebuild. `GET /_triad/projections` shows them. Also unreleased
(0.2.0).

## Live views and list pages

Unreleased (0.2.0), in `triad-rs-web` ([web.md](web.md)). A page shows one of two things, and
each has its own way to stay live:

| The page shows | Read it from | Live with |
|---|---|---|
| One aggregate: its state and its command forms | the aggregate (`Feature`, `View`) | the aggregate's live view: one render per changed aggregate, sent to every open page for it |
| Anything across aggregates: a list, a total, a dashboard | a declared query over a projection | `QueryDecl::live()` plus `WebApp::live_query` / `live_query_rendered`: the query runs again on each wake |

- **A list page reads a projection, never every aggregate.** Declare a projection whose rows are
  the list (one row per item, the columns the page shows) and a query over it. Render it in
  your own route with `page(...)` and `Runtime::query`. `Feature` covers one aggregate per page.
  `.by_key` reads one row. A list query should take a limit, so its cost does not grow with
  the table.
- **Both wake on `Store::changes`.** That is a watch channel in `MemoryStore` and `LISTEN`/`NOTIFY`
  in Postgres. A wake carries no data. The view or the query is read again, so a missed or
  merged wake still ends on the current answer, and a reconnect starts with it.
- **A live query lags its projection.** The answer changes when the projection batch commits,
  shortly after the command. A page opened right after a command can find no row yet.
  Pawtrace waits for it: `read::query_fresh` re-runs the query on each change for up to two
  seconds (`demo/pawtrace/pawtrace-web/src/read.rs`). A page that must show the write it just
  made can render the aggregate's live view instead.
- **Forms stay on the aggregate.** A command form posts to the aggregate and re-renders its live
  view, even on a page whose numbers come from a live query. `examples/bank-web` does both:
  the forms are the `Account` live view, and the balance is the live `Balance` query.
- **Authorization is per connection.** A live query takes a `QueryRoute`, so `authorize` and
  `scope` run before the subscription is keyed, the same as the JSON route.

## Commands that need data from elsewhere

`decide` cannot do IO, so a command that depends on another system (a price, a credit check, whether an email is taken) takes one of three shapes:

- **Look it up first and put it in the command.** The HTTP handler or caller fetches the price and sends `Order::AddLine { sku, unit_price_cents }`. `decide` validates what it was given, and a scenario can state "a line at 0 cents is rejected" without a fake service. Use this when the caller is trusted, or when the value is checked again later.
- **Decide, then react.** `decide` records the intent (`PaymentRequested`). A policy ([below](#process-managers-and-policies)) calls the payment provider and sends the outcome back as a command (`RecordPayment` or `RecordPaymentFailure`). Use this when the IO is slow, can fail, or must not happen twice.
- **Keep the invariant in one aggregate.** "Email must be unique" across users is a set rule. Model the set as its own aggregate (`EmailRegistry`, keyed by the normalized email) and claim the email there before creating the user.

## Process managers and policies

Two shapes, and both are driven by code in `triad-runtime`:

- **The process is an aggregate.** Dunning, a saga step, anything that must remember where it
  is: model it as its own aggregate. `decide` stays pure. The example is
  [`examples/dunning`](../examples/dunning): `Subscription` emits `PaymentFailed`, and `Dunning`
  counts distinct payment ids and emits `Escalated` on the third.
- **The reaction names the next command.** Implement `Policy`. `react` takes the source event
  and a `PolicyContext` (metadata, stream id, event id, log position) and returns `Intent`s
  (`aggregate`, `id`, command JSON). `drive_policy` deserializes each new event for
  `P::Source`, calls `react`, and awaits your `dispatch` closure. The checkpoint is written
  after every record whose dispatches returned `Ok`, including events the policy ignores, so
  lag reaches zero. A failed dispatch is retried. Dispatch with
  `ExecuteOptions::idempotent` and the event id as the key: delivery is at-least-once.

`drive_policy` does not itself call `Runtime::execute`. The closure does, which keeps a policy
from hiding a write inside `decide`. The dunning saga test
(`crates/triad-runtime/tests/dunning.rs`) runs both policies on one `MemoryStore`.

## Timers

`schedule(store, &NewTimer { id, due_ms, aggregate, stream_id, command })` stores a command
for a future logical time. `due_ms` is the caller's clock, the same clock as `Ctx.now_ms`, not
the database clock. Scheduling the same id again does nothing. `fire_due(store, now_ms,
lease_ms, limit, fire)` claims due timers whose lease has expired (`FOR UPDATE SKIP LOCKED` on
Postgres), runs `fire`, and marks a timer complete only when `fire` returns `Ok`. A crash
before completion, or a lease that expires first, delivers the timer again. Use the timer id
as the command's idempotency key. `examples/dunning` schedules `EndTrial` at `ends_ms` and the
test jumps the clock from 500 to 1000.

## Idempotency

Two layers, and they compose:

- **Inside `decide`.** The command carries a domain id (a payment id) and the state remembers
  it, emitting no events the second time. That is how `Dunning` ignores a repeated payment.
- **Around the command.** `ExecuteOptions::idempotent(key)` (HTTP: the `Idempotency-Key`
  header) stores the command's fingerprint and its result in the same transaction as the
  events or the state row. The same key and the same command return the stored events and
  state and do not append again. A different command with that key is
  `triad.idempotency_mismatch` (HTTP 409). Postgres takes a transaction advisory lock on the
  key, so two concurrent requests append once. A no-op success is stored too.

Domain errors are not stored. A rejected command can be retried with the same key after the
state changes. The fingerprint is the JSON of the command. Keys do not expire.

## Optimistic concurrency

`Runtime::execute` loads the current version and writes only if it is unchanged. A race is
`triad.conflict` (HTTP 409, `Retry-After: 0`).

- `ExecuteOptions::at_version(n)` fails with that conflict, before `decide`, when the loaded
  version is not `n`. Send it from HTTP with the `x-expected-version` header.
- `ExecuteOptions::retrying(RetryPolicy::default())` reloads and retries a race. It does not
  retry a caller-supplied expected version, and it does not retry domain errors. The sleep uses
  a Tokio timer.

State-stored aggregates conflict on the whole row, so concurrent commands to one id lose all
but one. Retry is the intended response.

## Auth and tenant on the HTTP routes

`aggregate_routes` reads unauthenticated `x-actor`, `x-tenant`, `x-correlation-id` and
`x-causation-id` headers. For a real identity:

```rust
AggregateRoute::<Subscription, PostgresStore>::new("/subscriptions")
    .authorize(|headers| {
        let tenant = /* your auth layer */;
        Ok(request_ctx(headers).with_tenant(tenant).with_actor(actor))
    })
    .map_id(|ctx, raw| Ok(format!("{}:{raw}", ctx.tenant.clone().unwrap_or_default())))
    .build()
```

`authorize` runs before `decide`. A `Problem` from it is the HTTP response. The runtime fills
`ctx.aggregate_id` from the id it was called with when the caller left it empty, and copies
`actor`, `tenant`, `correlation_id` and `causation_id` onto the stored event.

## Panics

A panic in `decide` or `evolve` inside `Runtime::execute` becomes `triad.internal` (HTTP 500
problem+json). Nothing is saved. Scenarios still report the panic as a failed scenario. The
binary must be built with `panic = unwind` (the Rust default); `panic = abort` cannot be caught.
