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
   serde wire names. No `#[serde(tag = ..)]`, `untagged` or `flatten` on them.
5. Error codes look like `account.not_open` and are unique per application.
6. Start scenarios with `Self::scenario("name")` (not `Scenario::new`) inside `impl Spec`.
   Helper functions that build scenarios need `#[track_caller]`.
7. Never edit `examples/bank/triad.model.json` by hand; regenerate with `TRIAD_UPDATE=1 cargo test -p bank --test snapshot`.
