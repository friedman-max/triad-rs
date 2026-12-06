# Testing

How to test a triad-rs model and the services built on it. Each layer is marked **works today**, **written, not yet run**, or **planned** (see [status.md](status.md)).

| Layer | What it proves | Runs in plain `cargo test` | Status |
|---|---|---|---|
| Scenarios + gate | Behaviour, declarations, coverage | yes | works today |
| Invariants | State rules hold after every event | yes (inside scenarios) | works today |
| Model snapshot | The public model changed only on purpose | yes | works today |
| Runtime tests | Load / decide / save, concurrency, fail-closed | yes (memory store) | works today |
| HTTP tests | Routes, statuses, problem+json | yes (`tower::ServiceExt::oneshot`) | works today |
| Postgres tests | The same contract on a real database | only with `TRIAD_TEST_DATABASE_URL` | works today (verified manually; CI job added, not yet run on GitHub) |
| Ministack smoke | Outbox → SQS, export → S3 | script, needs Ministack | works today (verified manually; CI job added, not yet run on GitHub) |
| Property tests | Random command sequences keep invariants | — | **planned (M1a)** |
| Deterministic simulation | Faults, virtual time, replay | — | **planned (M2c)** |

## 1. Scenarios (the main loop)

A scenario is given events, then one or more `when` commands, each followed by an outcome. See the [tutorial](tutorial.md#step-7--all-the-scenarios) for a full set.

| Builder | Meaning |
|---|---|
| `Self::scenario("name")` | Start a scenario. Use this rather than `Scenario::new`, so the source location is recorded |
| `.given([events])` | Past history. It is replayed with invariants checked after each event |
| `.at(now_ms)` / `.as_actor("id")` | Set the `Ctx` for the following `when` steps. Put them **before** the `when` they apply to; they carry forward |
| `.when(command)` | Run `decide` on the current state |
| `.then_events([..])` | Outcome: exactly these events (compared with `PartialEq`) |
| `.then_no_events()` | Outcome: accepted, but no events |
| `.then_error("code")` | Outcome: rejected with this code |
| `.then_state("label", \|s\| ..)` / `.then_state_eq(&s)` | Extra check on the resulting state. It is not an outcome on its own |

Rules the gate enforces:

- every `when` needs an outcome;
- scenario names are unique per aggregate;
- `TODO…` names fail the gate, because they mark stubs you have not filled in;
- a command's declared errors and events must be exercised by **that command's** scenarios (strict).

One test runs them all, strictly:

```rust
#[test]
fn spec() {
    triad_core::assert_passes(&my_domain::app());
}
```

For a lenient run, use `triad_core::assert_passes_with(&app(), CheckOptions::lenient())`.

### Reading a failure

A failing `assert_passes` panics with JSON that has everything needed to fix the problem without opening other files:

- the scenario and its source line;
- `given` and the state before;
- the command and `ctx`;
- the command's declaration;
- expected vs actual;
- a `next` command to run.

Here is real output, after changing one expectation in the tutorial's scenarios to the wrong error (abridged):

```text
triad check failed:
{
  "failing_scenarios": [
    {
      "aggregate": "Task",
      "failures": [
        "expected error `task.already_done`, got `task.not_done`"
      ],
      "given": [ { "Created": { "title": "Buy milk" } } ],
      "next": "cargo run -q -- describe --json --no-schemas --aggregate Task",
      "scenario": "Reopening an open task is rejected",
      "source": "src/lib.rs:248",
      "state_before": { "completed_at_ms": null, "status": "Open", "title": "Buy milk" },
      "steps": [ { "detail": { "actual": { "error": "task.not_done", ... },
                               "declaration": { "emits": ["Reopened"], "errors": ["task.not_created", "task.not_done"] }, ... } } ]
...
```

A panic inside your own `decide` or `evolve` is caught and reported as a failed scenario, not a crashed test run. It is still a bug: make `evolve` total. The same panic inside `Runtime::execute` does not escape either: it becomes `triad.internal`, nothing is saved, and HTTP turns that into a 500 problem+json response. That catch needs `panic = unwind` (the Rust default).

## 2. Invariants

```rust
fn invariants() -> Vec<Invariant<Self>> {
    vec![Invariant::new("balance_within_overdraft",
        "Balance never drops below minus the overdraft limit.",
        |s| s.balance_cents >= -s.overdraft_limit_i64())]
}
```

They are checked:

- on the initial state;
- after each `given` event;
- after every event a scenario produces.

`A::replay_checked(&events)` returns the first violation together with its event index. The runtime uses it when loading event-sourced aggregates; a broken history comes back as `triad.corrupt`, not as silently wrong state. An example is in `examples/bank/tests/spec.rs` (`replay_checked_detects_a_corrupt_history`).

## 3. Model snapshot

`examples/<app>/tests/snapshot.rs` compares `app().catalog().without_locations()` to the committed `triad.model.json`. After an intended model change, regenerate it:

```sh
TRIAD_UPDATE=1 cargo test -p bank --test snapshot
```

`TRIAD_UPDATE` is refused when `CI` is set, and `scripts/check.sh` unsets it. A mismatch prints a structural diff (a changed required field is one line, not the whole document). If the diff is a breaking stored-event change, the file is not rewritten unless you also set `TRIAD_ACCEPT_BREAKING=1` after migrating stored data. The usual fix is `#[serde(default)]` or `EventDecl::version` plus `upcast_from`; see [patterns.md](patterns.md). `cargo triad check --against triad.model.json` reports the same break without rewriting the file.

## 4. Runtime and HTTP tests (in memory)

The runtime is async but needs no infrastructure:

```rust
let rt = Runtime::new(&bank::app(), MemoryStore::new());
let done = rt.execute::<Account>(&"acc-1".to_string(), &command, &Ctx::new(0)).await?;
```

The shape to copy, in a standalone project or in this repository:

```rust
let rt = Runtime::new(&app(), MemoryStore::new());
let done = rt.execute::<Account>(&id, &command, &Ctx::new(0)).await?;
let err = rt.execute_with::<Account>(&id, &command, &ctx, ExecuteOptions::at_version(1)).await?;
```

In this repository the same tests live in `crates/triad-runtime/tests/runtime.rs` (append, reload, domain errors, conflicts, state-stored saves), `crates/triad-runtime/tests/fail_closed.rs` (undeclared behaviour saves nothing), `crates/triad-runtime/tests/safety.rs` (panics, upcasters, retry, the global log) and `crates/triad-http/tests/http.rs` (the axum `Router` driven with `tower::ServiceExt::oneshot`, no socket). A project created with `cargo triad new` does not contain those paths; copy the snippet.

## 5. Postgres integration tests (opt-in)

`crates/triad-store-postgres/tests/postgres.rs` runs the same contract against a real database. Without the variable, each test prints `skipped:` and passes, so `cargo test` stays green on machines without Postgres.

```sh
# Use a *dedicated* database, not the one a running bank-server is using: `pending_outbox`
# claims unpublished rows for 30 seconds, which would stall that process's relay.
TRIAD_TEST_DATABASE_URL=postgres://triad:change-me-local-only@localhost:5432/triad \
  cargo test -p triad-store-postgres
```

On 2026-12-03, all eight tests passed against PostgreSQL 17 (dedicated local instance on port 55432, not the Compose app database). They cover:

- append, load and conflict;
- concurrent writers, where exactly one wins;
- a runtime round trip in both persistence modes;
- the outbox written with the change, then marked published (`published_at` is checked directly);
- a separate password;
- one outbox version per event on a multi-event append;
- concurrent relays never claiming the same row;
- an unmarked row becoming claimable again after the lease expires.

## 6. Ministack smoke test (opt-in)

`examples/local-ministack/smoke.sh` starts `bank-server`, sends commands, and checks that events reached SQS and that an export landed in S3. Run it with or without `DATABASE_URL`. See [examples/local-ministack](../examples/local-ministack/README.md).

## 7. Planned: property tests and simulation

**Not built yet.** DESIGN.md plans:

- `triad-test`: proptest state machines that generate command sequences and assert invariants (M1a);
- `triad-sim`: deterministic simulation with virtual time and seeded faults (M2c).

Until then:

- write scenarios for edge cases, as the bank example does for `MAX_AMOUNT_CENTS`;
- add plain `#[test]`s that call `decide`/`evolve` directly. `decide_is_total_even_for_extreme_overdraft_limits` in `examples/bank/tests/spec.rs` is an example.

## What `scripts/check.sh` runs

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
# + dependency denylist for domain crates (no tokio/axum/sqlx/... in pure code)
```

`--locked` keeps that run on `Cargo.lock`. Licenses, bans and sources are `cargo deny --locked check bans licenses sources` on a pull request. Advisories are included in `cargo deny --locked check`, which runs on push to `main`, every Monday, and on demand (`.github/workflows/supply-chain.yml`). Both are documented in [CONTRIBUTING.md](../CONTRIBUTING.md#supply-chain-checks).

`scripts/check-docs.sh` checks the docs and examples without Docker or AWS: links, shell syntax, the Compose file, hadolint, `terraform validate`, and the documented CLI commands. See [cli.md](cli.md#scriptscheck-docssh).
