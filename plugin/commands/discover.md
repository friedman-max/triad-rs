---
description: Interview the user about a vague idea, write the domain notes under docs/domain/, then scaffold a triad-rs project, add stub scenarios and run the gate.
---

Load the `triad-discovery` skill first, then `using-triad`. Load `triad-aggregate` and `triad-scenarios` when you start writing the model.

The idea (in the user's words; may be vague): $ARGUMENTS

## Steps

1. Agree a project name and a directory outside any Cargo workspace; run `cargo triad new <name>` there first (install the tool if `cargo triad --version` fails; do not clone triad-rs; ask before running `gh auth setup-git`, which edits `~/.gitconfig`). Write every note inside `<name>/docs/domain/`.
2. Follow the `triad-discovery` workflow: ask one topic at a time (frame, events, glossary, aggregates and invariants, policies and read models, persistence, contexts, examples), summarise, and get a yes before moving on.
3. Write `docs/domain/glossary.md`, `events.md` and `aggregates.md` from the skill's templates. Policies and read models use `drive_policy` and `project` (`docs/patterns.md`); do not invent another runner. Park unanswered questions as hot spots; do not guess.
4. Show the three files and wait for approval.
5. `cd <name>` and write the aggregate and declaration.
6. Run `cargo triad check` to get the stub scenarios, replace them with scenarios from the approved examples, and loop on `cargo triad check --json --strict` until it exits 0. Then run `cargo test`.

Finish with: the aggregates and their persistence, the scenario count, what is parked as hot spots, and what is planned (not built).
