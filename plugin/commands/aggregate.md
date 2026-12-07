---
description: Add a new aggregate to an existing triad-rs app, or a new command to an existing aggregate, with declaration and scenarios.
---

Load the `triad-aggregate` and `triad-scenarios` skills first.

Change requested: $ARGUMENTS

## Steps

1. Orient yourself:
   - read `app()`;
   - run `cargo triad describe --json --no-schemas`;
   - for an existing aggregate, run `query scenarios_for <Agg>.<Cmd>` on one command to learn the local style.
2. **New command:**
   - add the command variant, plus any new event variants and error variants (with `code()` arms);
   - handle the command in `decide` and the new events in `evolve`;
   - run `check --json`. It reports `command_not_declared` and `event_not_declared` with stubs. Complete the declaration with `.doc`, `.emits` and `.errors`, and give every new error an `ErrorDecl` with `.http` and `.hint`.
3. **New aggregate:** follow `docs/tutorial.md` steps 2–7, then register it in `app()` with the persistence the user asked for. If they did not say, choose `EventSourced` when history matters and `StateStored` otherwise, and state your choice. `cargo triad add aggregate` is unreleased (0.2.0). Use it only when `cargo triad --version` prints 0.2.0 and the project depends on this git repository, not on `triad-rs-core` 0.1.0 (that pin fails to compile the generated derives). Otherwise write the aggregate by hand.
4. Write scenarios: a happy path, and one per declared error. Repeat until `check --json --strict` exits 0.
5. **Web app:** if the project has a web UI (`src/bin/web/`, or a crate that depends on `triad-rs-web`), load the `triad-web` skill. A new command also needs its form in a view (`CommandForm`), and a changed command needs its form updated. Run `cargo triad query ui_for <Agg>.<Cmd>` to see which views render the form, then keep `assert_forms` green and regenerate `triad.ui.json` (`TRIAD_UPDATE=1 cargo test`). Release builds hide the `[dev]` notes; debug builds show the error code, hint and where to fix it.
6. Never rename or remove a stored event, or add a required field, without bumping `EventDecl` version and registering an upcaster. `cargo triad check --against` the previous catalog enforces this.
7. If the project has a snapshot test, run `TRIAD_UPDATE=1 cargo test -q -p <app> --test snapshot`. In the triad-rs repository finish with `scripts/check.sh` (exit 0). In a standalone project finish with `cargo test` and `cargo triad check --strict`.

Summarize what was added and paste the new `describe` output.
