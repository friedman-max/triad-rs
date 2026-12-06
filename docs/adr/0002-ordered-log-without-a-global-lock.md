# ADR 0002: Keep the event log in order without a global lock

- **Status:** Accepted. Built in 0.2.x. The benchmark has not been re-run.
- **Date:** 2026-12-04

## Why

**What the log is for.** Every event also goes into one shared log, `triad_log`. Each row gets a
position number: 1, 2, 3, and so on. Projections and policies read the log in that order and
remember the last position they handled.

**The problem.** Postgres hands out the position number when a transaction *writes* the row, not
when it *commits*. So this can happen:

| Time | Transaction A | Transaction B | A reader |
|---|---|---|---|
| 1 | takes position 5 | | |
| 2 | | takes position 6 | |
| 3 | | commits | sees 6, moves on from 6 |
| 4 | commits | | never sees 5 |

Event 5 is lost for that reader, for good. That was issue #6.

**Today's fix, and its cost.** The fix for issue #6 (in 0.2.0) makes every write take one global lock and hold it until the
commit is safely on disk, so positions follow commit order. It works, but writes now happen one at
a time across the whole database. The benchmark measured about 2,400 writes per second on a
small VM, with the server two-thirds idle and most database connections waiting for the lock.
On a cloud database such as AWS RDS, where saving a commit to disk is slower, it would be
lower still (we estimate 500 to 1,000 per second; not measured).

Event sourcing normally needs no global lock: each stream checks its own version, which triad-rs
already does. The lock exists only to keep the shared log in order.

**What others do.** None of these takes a global lock.

| Event store | How a reader handles a missing position |
|---|---|
| **Marten** (.NET, Postgres) | Waits at the gap. Skips it only once no transaction that could fill it is still running |
| **Axon** (Java, relational database) | Remembers the gap and checks it again on each read. Gives up after 60 seconds |
| **Emmett** (Node, Postgres) | Orders the log by transaction id instead of position, and reads only finished transactions |
| **Message DB** (Postgres) | Doesn't handle it, so a reader can miss late events |

**The options.**

| Option | Good | Bad |
|---|---|---|
| 1. Keep the lock | Simple, already works | Writes stay one at a time |
| 2. Order by transaction id (Emmett) | No lock, exact | Breaking change: the reader's place in the log becomes two numbers |
| 3. Skip a gap after a timeout (Axon) | No lock | A slow transaction can still lose its event |
| **4. Skip a gap only once it is provably empty (Marten)** | **No lock, exact, no API change** | **A transaction left open can make readers wait** |

**We choose option 4.**

## What

1. Writers stop taking the global lock (`LOG_LOCK`).
2. A reader stops at the first missing position.
3. Before skipping it, the reader asks Postgres: "Is any transaction still running that could hold
   this position?" While the answer is yes, it waits. Once the answer is no, the position will never
   be filled (its transaction rolled back), so it skips it.
4. Positions stay a single number. `read_all`, checkpoints and `LogRecord` don't change, so this
   can ship in a 0.2.x release.

## How

**How the reader knows a gap is empty.** When the reader first sees a gap, it asks Postgres for
a new transaction id. Ids only go up, so this one is newer than every transaction already
running, including the one that holds the gap. The gap is provably empty once every transaction
older than that id has finished. In SQL terms: the oldest transaction running now is newer than the
id it took (`pg_snapshot_xmin(pg_current_snapshot()) > noted`).

**Why that is safe.** The transaction holding the missing number took it before the later event
committed, so it already had a transaction id when the reader looked, and that id is older than
the reader's. That is true only if the writer had its id before `nextval` drew the position.
`deliver_and_commit` calls `pg_current_xact_id()` first, which assigns one. Any other insert
into `triad_log` must do the same, or a reader can skip that row.

**Why not just note a snapshot.** The first version of this ADR noted the reader's snapshot and
waited for `pg_snapshot_xmin(now) >= pg_snapshot_xmax(noted)`. That is not safe. On PostgreSQL 16
the snapshot taken while a hole is open is `xmin:xmin:` with an empty xip list. `xmin` is the
oldest still-open transaction, so the comparison is already true while that holder is open, not
only when a newer id was dropped from the list. A holder is often newer anyway: a transaction
gets its id at its first write and its position at its last. Either way the check can pass while
the holder is still open, and its event is lost. The fence is a fresh `pg_current_xact_id()`, and
readers wait until `pg_snapshot_xmin(pg_current_snapshot())` is greater than that id. A test
covers a holder whose id is newer than the transaction that commits past the hole, and it reads
again after that holder commits.

**Where the code goes.** All of it lives inside `PostgresStore`. The store keeps a small in-memory
list of the gaps it is waiting on. After a restart it simply finds them again. `MemoryStore` needs
no change, because it can't have gaps.

**What we don't need.** Marten also writes placeholder rows ("tombstones") for failed transactions,
so gaps close faster. triad-rs takes the position in the very last statement before the commit, so
gaps should be rare, and we leave tombstones out until they're needed.

**Running it.** Any transaction that still has an id keeps readers waiting: one left idle, a long
write, a prepared transaction, or a transaction in another database on the same server. So:

- recommend Postgres's `idle_in_transaction_session_timeout` in the deployment docs;
- show "waiting at position N" with the projection lag on the dev dashboard (`/_triad`);
- wake readers when the hole can move, because a rollback does not send `NOTIFY`.

**Done when:**

- the existing test with 16 concurrent writers still never misses an event;
- a rolled-back write leaves a gap that readers skip;
- an open transaction makes readers wait instead of skipping;
- the benchmark is re-run and the results are updated. **Not done.** The 2026-12-04 numbers
  are still in the README and `bench/README.md`; they were not measured again.

## Consequences

- **Better:** writes run in parallel again, so the write ceiling goes away (a test build without
  the lock doubled throughput on the benchmark VM).
- **Same:** readers never miss an event, and nothing changes for users of the API.
- **Worse:** reading the log is more complex code, and a transaction that never ends stalls
  projections until it does. That stall is visible and fixable; a lost event is neither.
