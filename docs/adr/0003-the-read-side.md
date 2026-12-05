# ADR 0003: The read side: declared projections, a projection runner, and queries

- **Status:** Accepted. Steps 1–3 are in this repository and covered by tests, including live queries (`QueryDecl::live`, a triad-web SSE route, the bank-web balance). `Lifecycle::Inline` stays refused: the fold is not inside the append transaction. Not published.
- **Date:** 2026-12-04
- **Background:** [cqrs-comparison.md](../cqrs-comparison.md) compares triad-rs with Marten, Wolverine and Axon in detail.

## Why

triad-rs is built on one idea: you declare your model, and the framework checks it. Commands,
events and errors are declared, and the gate fails if any of them has no scenario. That covers the
**write side**: changing data.

The **read side**, which answers questions such as "what is this account's balance?", gets none of
that today:

- **A projection is a hand-written loop.** `project()` calls your function for every log record.
  The gate can't see it, the catalog doesn't list it, and it has no scenarios.
- **One bad record stops a projection.** If your function fails on one event, the projection
  makes no further progress until someone fixes it.
- **Queries aren't part of the model.** You write your own HTTP routes for reads, so they aren't in
  the catalog, the OpenAPI document or the dashboard.

**What others do.**

| | Marten (.NET) | Axon (Java) |
|---|---|---|
| Projections | Declared, with three ways to run them: in the write's transaction, in the background, or computed on request. They can write to documents or to your own SQL tables | No projection concept; event handlers do the job |
| Running them | A background "daemon". One server runs each projection; progress is saved with the projection's data; a failing record is set aside so the rest continues | Event processors split the log into segments across servers; a dead-letter queue sets failing events aside |
| Queries | Not a concept; you query documents directly | A query bus, including "subscription queries" that keep sending updates |

## What

We extend "declared and checked" to the read side in three steps. Each step needs the one before.

**1. Declared projections.** A projection is a pure function, like `evolve`: given an event, it
updates one row. It is registered in the `App`, listed in the catalog, has scenarios ("given these
events, the row looks like this"), and the gate checks it. You choose how it runs:

| Mode | When the row is updated | Use it when |
|---|---|---|
| Inline | Not in this release. Registration fails with a clear error. A shared transaction needs a hook inside append, which this release does not change, because a fold after the commit can fail the caller for a command that already took effect | Read your own write by loading the aggregate, or accept a short lag with Background |
| Background | Shortly after, by the projection runner | The usual case |
| On request | Computed from the events each time, never stored | Rarely read, or cheap to compute |

**Where the rows are stored, and who creates the tables.** You pick one of two places:

| Storage | Who creates the table | When you add a projection |
|---|---|---|
| **One shared table, rows stored as JSON** (the default) | triad-rs, once, in `migrate()` | Nothing to do: it is just new rows in the same table |
| **Your own SQL table**, with real columns | triad-rs, from the projection's row type | triad-rs creates the table the first time the projection runs |

**Changing a projection: two ways, both supported.**

**Way 1: change the table in place (automatic).** When a projection starts, triad-rs compares its
row type with the table in the database and changes the table to match:

| You change the row type by… | triad-rs does |
|---|---|
| Adding a field | Adds the column |
| Removing a field | Drops the column |
| Changing a field's type | Changes the column's type if Postgres can convert it; otherwise drops and re-adds it |
| Renaming a field | Drops the old column and adds the new one (a diff can't tell a rename from a remove plus an add) |

Changing the table isn't enough on its own: a new column is empty for every existing row. So after
any change, triad-rs replays the event log through the projection and rewrites every row. Nothing is
lost by dropping a column, because the events still hold the data. While the replay runs, some rows
have the new shape and some the old one. Good for development and for small changes.

**Way 2: treat it as a new projection version.** You bump the projection's version, and triad-rs:

1. creates a new table for the new version, next to the old one (in the shared JSON table, a
   new set of rows under the new version instead);
2. fills it by replaying the event log from the start;
3. switches reads to the new table once it has caught up;
4. leaves the old table for you to drop when you're ready.

The stored rows of the old version stay in place until the new one is complete. A declared
query does not decode that old JSON as the new row type: the GET returns
`503 triad.projection_rebuilding` until cutover, then the new shape. There is no second reader
to keep serving the old Rust type while only the new type is in the process.
Use this in production, or whenever reads must stay correct during the change.

**Safety nets.**

- `cargo triad check` warns when a row type changed, and says which way will be used: a version
  bump means way 2, no bump means way 1.
- Way 1 is off unless `TRIAD_PROJECTION_AUTO_MIGRATE=1`. That setting adds columns and applies
  casts Postgres accepts. Dropping or recreating a column also needs
  `ProjectionRunner::allow_drop_columns(true)`. A table triad did not create, and any name
  starting with `triad_`, is never altered. With way 1 off, `cargo triad check` shows the SQL
  it would run, and the projection doesn't start until the table matches or you bump the version.

This is close to Marten, which also migrates its SQL projection tables in place and uses projection
versions for side-by-side rebuilds.

**2. A projection runner.** One background task that keeps every projection up to date:

- exactly one server runs each projection (a Postgres session advisory lock per projection,
  taken before any table change or replay; the first checkpoint insert does not overwrite an
  existing one);
- progress is saved in the same transaction as the projection's rows, so a crash can't apply an
  event twice;
- an event that fails is set aside for that one stream, and everything else carries on;
- it wakes up when the log changes (`Store::changes`, added in #17) instead of polling;
- a rebuild with a new version (see above) writes into new tables beside the old ones, then
  switches over, so reads never see a half-built projection.

**3. Declared queries.** A query names the projection it reads and its parameters. It is in the
catalog, the model OpenAPI document and the dashboard, and the gate asks for a scenario, whether
or not HTTP serves it. Mounting the GET is explicit (`Api::query` / `Api::query_route`), with
its own authorize and parameter-scope hooks, and `.by_key` reads one row. A query marked
[`QueryDecl::live`](../../crates/triad-core/src/query.rs) is pushed to a page over SSE: the
server wakes on `Store::changes` (including a projection commit), re-runs the query, and sends
the answer with the triad-web writer. The wake carries no row, so a missed wake still leaves
the next answer current. `examples/bank-web` shows the account balance this way.

**Later, when an app needs them:**

- loading an aggregate as it was at a version or a date (small; good for debugging);
- saving snapshots of long streams, thrown away automatically when the state type changes;
- an inbox for messages from other systems, and a reusable relay for the outbox;
- process managers that remember state between events.

**Not doing:**

- a query bus or a command bus: calls stay typed and direct;
- a central event server like Axon Server: Postgres is enough;
- finding handlers by naming conventions: explicit declarations are what the gate checks;
- consistency across several streams at once ("dynamic consistency boundaries"): a big change
  that needs a real use case first.

## How

A sketch of the API, so the shape is clear. The names may change when we build it.

```rust
impl Projection for AccountBalance {
    const NAME: &'static str = "AccountBalance";
    fn key(record: &LogRecord) -> Option<String>;                  // which row an event updates
    fn apply(row: Option<Self>, record: &LogRecord) -> Option<Self>; // None deletes the row
    fn scenarios() -> Vec<ProjectionScenario<Self>>;
}

App::new("bank")
    .aggregate::<Account>(Persistence::EventSourced)
    .projection::<AccountBalance>(Lifecycle::Background);

Declaration::new()
    .query(QueryDecl::new("Balance").reads::<AccountBalance>());
```

**The rules that don't change:** projections are pure (no IO, no clock), everything is declared
up front and appears in the catalog, everything can be tested with scenarios without a database,
and the gate checks it all.

**Order of work:**

1. ADR 0002 first (the log without a global lock), because the runner reads that log.
2. Declared projections and the runner, together.
3. Declared queries, including live ones.

**Done when:** each step works on the in-memory store and on Postgres, `examples/bank` uses it,
the docs and `status.md` describe it, and `cargo triad check --strict` covers it.

## Consequences

- **Better:** the read side gets the same guarantees as the write side: declared, visible in the
  catalog and on the dashboard, and covered by scenarios. One bad event no longer stops a whole
  projection.
- **Same:** `read_all`, `project()` and `drive_policy` stay, for anything the new pieces don't
  cover.
- **Worse:** more framework to learn and maintain. The runner adds moving parts (locks, set-aside
  events, rebuilds) that need good dashboard visibility. Changing tables automatically (way 1)
  drops columns and briefly mixes old and new rows, which is why production can switch it off and
  use a new version instead.
