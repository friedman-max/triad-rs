# ledger — state-stored example

`Ledger` is a tiny aggregate that records up to `MAX_ENTRIES` entries. It is registered as `Persistence::StateStored`. It shows that the gate, the scenarios and the runtime work the same way when the state row, not the event stream, is the source of truth. **Works today.**

```sh
cargo test -p ledger
cargo run -q -p ledger-triad -- describe
```

The runtime and Postgres tests use it for the state-stored path: `crates/triad-runtime/tests/runtime.rs` and `crates/triad-store-postgres/tests/postgres.rs`.
