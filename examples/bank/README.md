# bank — event-sourced example

The reference domain crate. It defines one `Account` aggregate with:

- commands: `Open`, `Deposit`, `Withdraw`;
- events: `Opened`, `Deposited`, `Withdrawn`;
- 5 error codes, 2 invariants and 12 scenarios.

It is registered as `Persistence::EventSourced`. **Works today.**

| File | What to look at |
|---|---|
| [`src/lib.rs`](src/lib.rs) | `app()`, the registry |
| [`src/account.rs`](src/account.rs) | state, enums, `decide`/`evolve`, `declaration()`, invariants, scenarios |
| [`tests/spec.rs`](tests/spec.rs) | `assert_passes`, catalog assertions, `replay_checked`, totality test |
| [`tests/snapshot.rs`](tests/snapshot.rs) + `triad.model.json` | committed model |

```sh
cargo test -p bank
cargo run -q -p bank-triad -- check --strict     # 12 scenarios, 0 failed, PASS
cargo run -p bank-server                         # serve it: see ../bank-server
```

The domain crate is pure: no async, no I/O. The CLI lives in [`../bank-triad`](../bank-triad) and the HTTP service in [`../bank-server`](../bank-server).
