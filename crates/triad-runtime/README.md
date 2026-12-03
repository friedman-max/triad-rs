# triad-rs-runtime

The library is imported as `triad_runtime`.

Async `Runtime` that executes aggregates against a `Store` port, with an in-memory store. Fails closed on undeclared events/errors and invariant breaks.

Part of [triad-rs](https://github.com/justhamade/triad-rs), a pre-release Rust framework where one domain model is the spec, the tests and the AI's context. See the [quickstart](https://github.com/justhamade/triad-rs/blob/main/docs/quickstart.md) and [docs/status.md](https://github.com/justhamade/triad-rs/blob/main/docs/status.md) for what works today.

License: MIT OR Apache-2.0.
