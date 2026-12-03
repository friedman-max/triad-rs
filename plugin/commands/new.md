---
description: Create a new triad-rs project with `cargo triad new`, add the first aggregate and scenarios, and run the gate.
---

Load the `using-triad` and `triad-aggregate` skills first.

Create a new triad-rs app for: $ARGUMENTS

## Steps

1. Check the tooling: `cargo triad --version`. If it is missing, install it with `cargo install --git https://github.com/justhamade/triad-rs cargo-triad` (until the work is merged to `main` add `--branch docs-examples`; the repository is private: if Cargo cannot authenticate, ask the user before running `gh auth setup-git`, which edits their global `~/.gitconfig`, or set `CARGO_NET_GIT_FETCH_WITH_CLI=true` for that one command). Do not clone triad-rs to use it. Create the project in a directory the user chose, outside any Cargo workspace (`cargo triad new` refuses to create it inside one).
2. Choose a package name `<app>` (lowercase, `-` or `_` allowed) and an aggregate name (PascalCase). If the idea is still vague, load `triad-discovery` and run `/triad-rs:discover` first.
3. Run `cargo triad new <app>` and `cd <app>`. Then `cargo triad doctor` and `cargo triad check`: the sample `Task` aggregate must pass before you change anything. The project is standalone; it is not a member of any workspace.
4. Replace the sample `Task` in `src/lib.rs` with the real aggregate, or keep it and add yours beside it:
   - state, command, event and error types;
   - `impl Aggregate`;
   - `impl Spec` with **at least** one happy-path scenario per command;
   - `app()` registering it with the chosen `Persistence` (keep `.runner("cargo triad")`).
5. Run `cargo triad check --json --strict` and fix every violation; the stubs tell you what is missing.
6. Run `cargo test`: `tests/spec.rs` runs the same scenarios as a normal Rust test.
7. Inside a clone of triad-rs itself (workspace members under `examples/`), use `examples/tasks` as the template and `-p <app>-triad` instead; finish with `scripts/check.sh`.

Finish with a short summary: the aggregate, its commands, events and errors, the number of scenarios, and the output of `cargo triad describe`.
