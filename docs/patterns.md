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
        // apply record.payload to the read model
    }
}
```

`fold_log` is that loop for one page. Rebuild by starting at position 0. The outbox is the
delivery queue for the relay, not the projection source: `mark_published` is global, so two
consumers cannot share it.

## Process managers and policies

Two shapes:

- **The process is an aggregate.** Dunning, a saga step, anything that must remember where it
  is: model it as its own aggregate. A driver reads `read_all` (or the outbox, if it is the
  only consumer) and calls `Runtime::execute` with the next command. `decide` stays pure and
  idempotent because the state remembers what it has already done.
- **The reaction is stateless.** Implement `Policy`. `react` turns one source event plus
  `EventMeta` into `Intent`s (`aggregate`, `id`, command JSON). The caller deserializes and
  executes them. The runtime does not dispatch intents itself, so a policy cannot hide a write
  inside `decide`.

There is no timer service. A process aggregate stores the time it cares about (`ctx.now_ms` or
a field on the command) and an external scheduler sends the command when that time arrives.

## Idempotency

The supported pattern is inside `decide`: the command carries the key (a payment id, an
idempotency token) and the state remembers the keys it has already applied, emitting no events
the second time. That decision is saved in the same transaction as the events.

An HTTP `Idempotency-Key` checked in a side table is not transactional with the command. There
is no hook that writes application rows in the store's transaction. Use the domain key when a
retry must not double-apply.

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
