# triad-rs

**Your domain model, written once as ordinary Rust, is the spec, the test suite, the docs and the AI's context.**

> **Status: design exploration + M0 prototype.** No release, no stable API. This repository currently holds the merged design doc, the research behind it, and a small compiled reference spike of "M0". It is not a TriadJS successor; it is a sibling that is meant to share a model schema with [TriadJS](https://github.com/justhamade/triadjs).

## What it is

An AI-first backend framework in Rust built around a pure `decide`/`evolve` domain core (DDD, pluggable event-sourced or state-stored persistence per aggregate). One registered model produces:

- a machine-readable **catalog** (`triad describe --json`) with sliced queries for coding agents (MCP planned),
- **given/when/then scenarios** that are tests, docs and (later) Gherkin,
- a **coverage gate** that fails the build if a command has no scenario,
- later: property tests, deterministic simulation, OpenAPI/AsyncAPI, an outbox runtime, and a `triad dev` local stack (Postgres + Ministack).

## Read this first

- **[docs/DESIGN.md](docs/DESIGN.md)** — the design, written so a coding agent can build from it (start at §12, "M0").
- Workspace root (`crates/`, `examples/`) — the compiled, tested M0 prototype (`scripts/check.sh`). On the `design-doc` branch it lives under `docs/spike/`.
- [docs/research/](docs/research/) — prior-art, AI-context-tooling and infra-from-code research, the two model answers, and the Opus design review.

## Try the prototype (branch `m0-prototype`)

```bash
scripts/check.sh                                        # fmt, clippy -D warnings, tests, dependency denylist
cargo run -q -p bank-triad -- check --strict
cargo run -q -p bank-triad -- describe --json --no-schemas
```

Requires a recent stable Rust toolchain (edition 2024, MSRV 1.85).
