# AGENTS.md — working in this repo

Run these before you say you are done (one command: `scripts/check.sh`):

    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --workspace

Ask the model, don't grep for it (the per-app binary lives in its own crate):

    cargo run -q -p bank-triad -- describe --json --no-schemas      # whole model, small
    cargo run -q -p bank-triad -- describe --json --aggregate Account
    cargo run -q -p bank-triad -- query uncovered_commands           # your to-do list
    cargo run -q -p bank-triad -- query scenarios_for Account.Withdraw
    cargo run -q -p bank-triad -- check --json --strict

Rules (the gate enforces most of them):

1. Domain crates stay synchronous: no tokio/async/IO crates. `decide` and `evolve` are pure.
2. Every command needs at least one scenario. Adding a command variant means: add it to
   `declaration()`, add a scenario. `check` tells you exactly what is missing.
3. Declare what each command may `emits` and `errors`; undeclared behaviour fails.
4. Commands and events are enums using serde's default external tagging; variant names are the
   serde wire names. No `#[serde(tag = ..)]`, `untagged`, `flatten`, `#[serde(skip)]` /
   `skip_serializing` / `other`, or `#[schemars(skip)]` on them (skipped variants are invisible
   to the M0 gate).
5. Error codes look like `account.not_open` and are unique per application.
6. Start scenarios with `Self::scenario("name")` (not `Scenario::new`) inside `impl Spec`.
   Helper functions that build scenarios need `#[track_caller]`.
7. Never edit a committed `triad.model.json` by hand; regenerate with
   `TRIAD_UPDATE=1 cargo test -p bank --test snapshot` (same for `-p ledger`). The committed file is location-free but includes schemas.
8. Every scenario step needs an outcome: `then_events`, `then_no_events` or `then_error`
   (`then_state*` is an extra check, not an outcome). Rename `TODO…` stub scenarios.
   Put `.at(now_ms)` / `.as_actor(..)` *before* the `when` they apply to (they carry forward).
9. `evolve` must be total (use saturating/checked arithmetic); a panic in user code is reported as
   a failed scenario, not a crash, but it is still a bug.
10. `check` exits 0 = pass, 1 = failed gate, 2 = usage error. `--strict` turns warnings into errors.
