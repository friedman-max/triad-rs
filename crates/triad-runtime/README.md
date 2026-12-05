# triad-rs-runtime

The library is imported as `triad_runtime`.

Async `Runtime` that executes aggregates against a `Store` port, with an in-memory store. Fails closed on undeclared events/errors and invariant breaks.

Part of triad-rs. 0.1.0 is on crates.io (`Runtime`, `MemoryStore`, the `Store` port, an outbox). This repository is 0.2.0 and is not published. Projections, policies, timers, the state cache and the global log are unreleased (0.2.0). The source repository is private.

License: MIT.
