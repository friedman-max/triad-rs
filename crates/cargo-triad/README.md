# cargo-triad

`cargo triad new <name>` scaffolds a project; `cargo triad describe|check|query|doctor` runs its model gate.

```sh
cargo install --git https://github.com/justhamade/triad-rs cargo-triad
cargo triad new my-app && cd my-app && cargo triad check
```

Part of [triad-rs](https://github.com/justhamade/triad-rs), a pre-release Rust framework where one domain model is the spec, the tests and the AI's context. See the [quickstart](https://github.com/justhamade/triad-rs/blob/main/docs/quickstart.md) and [docs/status.md](https://github.com/justhamade/triad-rs/blob/main/docs/status.md) for what works today.

License: MIT OR Apache-2.0.
