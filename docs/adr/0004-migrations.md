# ADR 0004: Migrations: what changes the database, and who does it

- **Status:** Accepted. Built. Rule 3 is the projection-table behaviour in [ADR 0003](0003-the-read-side.md) (way 1 and way 2), covered by the projection tests. A CI job that runs the previous release's Postgres tests still waits on release tags.
- **Date:** 2026-12-04

## Why

A triad-rs app keeps four kinds of data in Postgres, and each one changes in a different way:

1. **triad-rs's own tables:** events, the log, the outbox, checkpoints and so on.
2. **Your own tables:** anything your app stores outside triad-rs.
3. **Projection tables:** the read side ([ADR 0003](0003-the-read-side.md)).
4. **The events themselves**, whose shape changes as your model changes.

Today the rules for these are spread over `infra.md`, `upgrading.md`, `patterns.md` and ADR 0003.
This ADR puts them on one page, so it is clear who changes what, and why stored events are never
changed.

## What

| Data | Who changes it | How |
|---|---|---|
| 1. triad-rs's tables | triad-rs | `PostgresStore::migrate()` at startup |
| 2. Your tables | You | Your own migrations (for example `sqlx::migrate!`) |
| 3. Projection tables | triad-rs | From the projection's row type (ADR 0003) |
| 4. Stored events | Nobody | Never rewritten. Old events are converted when they are read |

**Rule 1: triad-rs migrates its own tables, at startup.**

- The SQL files are built into the `triad-rs-store-postgres` crate. `migrate()` runs the ones
  that haven't run yet, each in its own transaction, and records them in
  `triad_schema_migrations`.
- That table is triad-rs's alone. Your migrations use their own table (sqlx's is
  `_sqlx_migrations`), so the two never get in each other's way.
- It is safe to call `migrate()` on every start, from every server. A lock makes servers that
  start together take turns.
- Migrations only go forward. There is no "down".
- A migration is never edited once it has been released. `migrate()` refuses to start if a
  migration it already ran has changed, or if the database has a migration this version doesn't
  know (usually a newer triad-rs ran first).
- **New:** a triad-rs migration must work while servers on the previous release are still
  running, so you can upgrade one server at a time. Adding a table, a column or an index is fine.
  Removing or renaming something takes two releases: the first stops using it, the second removes
  it.

**Rule 2: your tables are yours.** Use any migration tool you like against the same database.
triad-rs doesn't read your tables or your migration history, and you don't touch its tables.

**Rule 3: projection tables follow the projection's row type.** Either triad-rs changes the
table in place and refills it, or you bump the projection's version and it builds a new table
beside the old one. [ADR 0003](0003-the-read-side.md) has the details.

**Rule 4: stored events are never rewritten.** An event is a record of something that happened.
When its shape changes, you raise the event's version and add an *upcaster*: a function that
turns the old shape into the new one. triad-rs runs it every time an old event is read, so your
code only ever sees the current shape. `cargo triad check --against` your previous model (and the
model snapshot test) fails if an event changes shape without one.

- **New:** a triad-rs migration may change what is stored *around* an event (as 0.2.0 did when it
  made every event id unique), but it never changes the event's data (its payload).
- State-stored aggregates are different: their row is the current state, not a history. A new
  required field needs `#[serde(default)]`, or a data migration you write yourself.

## How

Rules 1, 2 and 4 already work this way. The two rules marked **new** are in
[CONTRIBUTING.md](../../CONTRIBUTING.md#adding-a-triad-rs-migration) (#27). `scripts/check.sh`
refuses non-additive SQL in a migration added after the baseline, unless the file carries the
reviewed marker, and a test keeps the checksum of every released migration (#28). Still open: a CI job that runs the previous release's Postgres tests against the new schema
(#28). It needs the `v0.1.0` and `v0.2.0` tags, which do not exist yet. Rule 3 is built
(ADR 0003): way 1 and way 2, tested in `triad-store-postgres`.

**Done when:** the contributor guide states the rules for new triad-rs migrations, and the docs
above link here.

## Consequences

- **Better:** one place answers "what changes my database, and who does it". Upgrading triad-rs
  one server at a time is safe, because its migrations only add things.
- **Same:** nothing changes for existing apps. Your migrations, `migrate()` and upcasters all work
  as before.
- **Worse:** removing anything from triad-rs's tables takes two releases. Old events stay in their
  old shape forever, so the chain of upcasters only grows. That is the price of never losing what
  happened.
