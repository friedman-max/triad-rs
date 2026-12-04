# triad-rs-core

The library is imported as `triad_core` (`use triad_core::…`).

Pure `decide`/`evolve` aggregates, declarations, given/when/then scenarios, the registry and the machine-readable model catalog, plus OpenAPI 3.1 and Mermaid output from it. `#[derive(Variants)]` and `#[derive(DomainError)]` (default `derive` feature) declare names, error codes, HTTP statuses and hints once. No async, no IO. The crate documentation starts with a complete, tested example.

Part of [triad-rs](https://github.com/justhamade/triad-rs), a pre-release Rust framework where one domain model is the spec, the tests and the AI's context. See the [quickstart](https://github.com/justhamade/triad-rs/blob/main/docs/quickstart.md) and [docs/status.md](https://github.com/justhamade/triad-rs/blob/main/docs/status.md) for what works today.

License: MIT.
