# triad-rs-core

The library is imported as `triad_core` (`use triad_core::…`).

Pure `decide`/`evolve` aggregates, declarations, given/when/then scenarios, the registry and the machine-readable model catalog, plus OpenAPI 3.1 and Mermaid output from it. `#[derive(Variants)]` and `#[derive(DomainError)]` (default `derive` feature) declare names, error codes, HTTP statuses and hints once. No async, no IO. The crate documentation starts with a complete, tested example.

Part of triad-rs. 0.1.0 of this crate is on crates.io. This repository is 0.2.0 and is not published; the source repository is private. `cargo install cargo-triad` (0.1.0) can `new`, `doctor`, `describe`, `check` and `query`. `add`, `dev` and `--with` are unreleased (0.2.0) and need `cargo install --git https://github.com/justhamade/triad-rs cargo-triad` plus libraries from that same git URL. A 0.1.0 pin cannot compile `add`.

License: MIT.
