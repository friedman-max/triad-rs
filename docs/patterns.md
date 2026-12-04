# Patterns the framework supports

These are the ways to build the pieces a service needs beyond one command on one aggregate.
Each one is either a small API that exists today or an explicit pattern you write yourself.
Anything not listed here is still planned; see [status.md](status.md).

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
more than one model binary needs `-p <package>` or `--workspace`.

## Event evolution

Stored events are immutable. `cargo triad check --against triad.model.json` compares the code's
catalog with that file and fails when:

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

`Store::read_all(after_position, limit)` returns `LogRecord`s in global order. Event-sourced
and state-stored events are both there. Each record has a position, an event id, the stream
version, the schema version, and the actor, tenant, correlation id and causation id copied
from `Ctx`.

```rust
let mut cursor = 0;
loop {
    let page = store.read_all(cursor, 500).await?;
    if page.is_empty() { break; }
    for record in &page {
        cursor = record.position;
        // apply the record to the read model
    }
}
```

Payloads in the log are stored as they were written, so an event recorded before a schema
bump still has its old shape. Decode with `decode_record::<A>(&A::declaration(), record)`,
which runs the declared upcasters, instead of `serde_json::from_value(record.payload)`. Build
the declaration once, outside the loop. `drive_policy` decodes this way already.

`fold_log` is that loop for one page. The runner is `project(store, name, batch, apply)`. It
reads after the checkpoint named `name`, calls `apply` for each record, then writes the
checkpoint once. A crash before that write replays the page, so `apply` must be idempotent
(ignore an event id you have already folded). `reset_projection` sets the checkpoint to 0.
`FollowReport` is the last position, the log head, the lag (`head - position`) and how many
records this call applied. One call reads one page; call it again while `lag` is greater than
zero. The outbox is the delivery queue for the relay, not the projection source:
`mark_published` is global, so two consumers cannot share it.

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
