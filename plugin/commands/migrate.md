---
description: Plan and start migrating an existing service to triad-rs, one bounded context at a time (read-only on the legacy code): inventory, contexts, characterization scenarios, scaffold, gate.
---

Load the `triad-migration` skill first, then `triad-discovery`, `triad-aggregate` and `triad-scenarios` as you reach those steps.

What to migrate (a path, repository or description of the legacy system): $ARGUMENTS

## Steps

1. Follow the `triad-migration` rules: the legacy system is read-only (never write inside its directory or repository); no planned tooling is called; one writer per fact.
2. Agree a directory outside the legacy tree and outside any Cargo workspace, and run `cargo triad new <context>` there first (install the tool if `cargo triad --version` fails; ask before running `gh auth setup-git`, which edits `~/.gitconfig`). Inventory the legacy code and write `migration/INVENTORY.md` in the new project. List open questions.
3. Propose bounded contexts and an order as a table and wait for the user to choose the first one.
4. Write characterization scenarios for it from real examples. Ask about each `LEGACY BUG`.
5. Model the aggregate in the new project (start state-stored), and loop on `cargo triad check --json --strict` until it exits 0; then `cargo test`.
6. Describe, do not perform, the side-by-side run, cut-over and rollback; write them into `migration/PLAN.md`.

Finish with: the context chosen, the scenario count and gate result, decisions recorded, open questions, and what is planned (not built).
