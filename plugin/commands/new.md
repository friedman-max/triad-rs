---
description: Create a new triad-rs project with `cargo triad new`, add the first aggregate and scenarios, and run the gate.
---

Load the `using-triad` and `triad-aggregate` skills first.

Create a new triad-rs app for: $ARGUMENTS

## Steps

1. Check the tooling: `cargo triad --version`. If it is missing and the user wants the published path, install it with `cargo install cargo-triad` (crates.io 0.1.0). Do not clone triad-rs just to use 0.1.0. `add`, `dev` and `--with` are unreleased (0.2.0): install with `cargo install --git https://github.com/justhamade/triad-rs cargo-triad` only when the user can read that private repository and asked for those commands. Create the project outside any Cargo workspace (`cargo triad new` refuses to create it inside one).
2. Choose a package name `<app>` (lowercase, `-` or `_` allowed) and an aggregate name (PascalCase). If the idea is still vague, load `triad-discovery` and run `/triad-rs:discover` first.
3. Run `cargo triad new <app>` and `cd <app>`. If `cargo triad --version` prints 0.1.0, `new` wrote a git dependency on the private repository and `check` cannot fetch it. Replace the two `git = "https://github.com/justhamade/triad-rs"` lines in `Cargo.toml` with `version = "=0.1.0"` (keep `package = "triad-rs-core"` and `package = "triad-rs-cli"`). A binary built from this repository can skip that edit: `cargo triad new <app> --version 0.1.0`. Then `cargo triad doctor` and `cargo triad check`: the sample `Task` aggregate must pass before you change anything. The project is standalone; it is not a member of any workspace.
4. Replace the sample `Task` in `src/lib.rs` with the real aggregate, or keep it and add yours beside it:
   - state, command, event and error types;
   - `impl Aggregate`;
   - `impl Spec` with **at least** one happy-path scenario per command;
   - `app()` registering it with the chosen `Persistence` (keep `.runner("cargo triad")`).
5. Run `cargo triad check --json --strict` and fix every violation; the stubs tell you what is missing.
6. Run `cargo test`: `tests/spec.rs` runs the same scenarios as a normal Rust test.
7. Inside a clone of triad-rs itself (workspace members under `examples/`), use `examples/tasks` as the template and `-p <app>-triad` instead; finish with `scripts/check.sh`.

Finish with a short summary: the aggregate, its commands, events and errors, the number of scenarios, and the output of `cargo triad describe`.
