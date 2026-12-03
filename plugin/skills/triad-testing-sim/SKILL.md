---
name: triad-testing-sim
description: Use when deciding how to test triad-rs code beyond scenarios - runtime and HTTP tests with MemoryStore and tower oneshot, opt-in Postgres tests (TRIAD_TEST_DATABASE_URL), the Ministack smoke test, replay_checked, model snapshots - or when someone asks for property tests, fuzzing or deterministic simulation (triad-test / triad-sim are planned, not built).
---

# Test layers: what exists and what is planned

| Layer | How | Status |
|---|---|---|
| Scenarios + gate | `triad_core::assert_passes(&app())` in `tests/spec.rs` | works today |
| Invariants and replay | `Aggregate::invariants()`, `A::replay_checked(&events)` | works today |
| Model snapshot | `tests/snapshot.rs` against `triad.model.json` | works today |
| Runtime | `Runtime::new(&app(), MemoryStore::new())` in `#[tokio::test]`. In the triad-rs clone the examples are `crates/triad-runtime/tests/`; a standalone project copies the snippet from `docs/testing.md` | works today |
| HTTP | Build the `Router` and call `.oneshot(Request)` (`tower::ServiceExt`). The clone's example is `crates/triad-http/tests/http.rs` | works today |
| Postgres | `TRIAD_TEST_DATABASE_URL=postgres://… cargo test -p triad-store-postgres`. Without the variable the tests print `skipped:` and pass | works today |
| AWS emulation | `examples/local-ministack/smoke.sh` (Ministack + `aws` CLI) | works today |
| Property tests (`triad-test`, proptest state machines) | — | **planned, M1a: does not exist** |
| Deterministic simulation (`triad-sim`: virtual time, seeded faults, replay) | — | **planned, M2c: does not exist** |

## Until property tests and simulation exist

Do not add `triad-test` or `triad-sim` dependencies; they do not exist. Do this instead:

1. **Edge-case scenarios.** Boundaries such as max amounts, an empty or overlong title, a repeated command, and a command before creation.
2. **Plain unit tests** that call `decide`/`evolve` directly with extreme values, to prove totality. Example: `decide_is_total_even_for_extreme_overdraft_limits` in `examples/bank/tests/spec.rs`.
3. **`replay_checked`** on hand-built histories, to prove that invariants catch corrupt data (`replay_checked_detects_a_corrupt_history`).
4. **Concurrency** at the store level. `concurrent_writers_one_wins` in `crates/triad-store-postgres/tests/postgres.rs` uses `tokio::join!` on two writers.
5. If the human explicitly wants randomized testing now, use `proptest` as a **dev-dependency** of the domain crate. The denylist only checks normal dependencies. Generate command sequences, fold them with `decide`/`evolve`, and assert the invariants. Say clearly that this is ad hoc and not the planned `triad-test` API.

## Gated tests pattern (keep `cargo test` green without infrastructure)

```rust
let Ok(url) = std::env::var("TRIAD_TEST_DATABASE_URL") else {
    eprintln!("skipped: set TRIAD_TEST_DATABASE_URL to run Postgres integration tests");
    return;
};
```

In the triad-rs repository, done means `scripts/check.sh` exits 0, and `scripts/check-docs.sh` when docs or examples changed. In a standalone project, done means `cargo test` and `cargo triad check --strict` exit 0. A panic in `decide`/`evolve` fails the scenario and, at runtime, becomes `triad.internal` with nothing saved.
