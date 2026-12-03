---
description: Run the triad-rs gate and the repository checks, then fix failures by violation kind.
---

Load the `triad-cli` skill first, and `triad-scenarios` or `triad-aggregate` when fixing.

Scope (an app name, or empty for all): $ARGUMENTS

## Steps

1. In a standalone project run `cargo triad check --json --strict`. Add `--against triad.model.json` when that file exists. In the triad-rs workspace run `cargo triad check --workspace --json --strict`, or one app with `cargo triad -p <app>-triad check --json --strict`.
2. Group `violations[]` by `kind` and fix them:
   - `command_without_scenario`, `todo_scenario_name`, `*_never_exercised`, `*_never_emitted` → add or rename scenarios;
   - `command_not_declared`, `event_not_declared`, `declared_without_variant`, `dangling_reference`, `error_declaration_mismatch` → fix `declaration()` (stubs are attached);
   - `scenario_failed` → read `message` and `source`, and fix the code or the expectation;
   - `invalid_error_code`, `reserved_error_code`, `duplicate_*`, `invalid_name` → rename;
   - `event_breaking_change` → add `#[serde(default)]`, or bump `EventDecl::version` and register `upcast_from` / `upcast_renamed_from` (see `docs/patterns.md`).
3. In a standalone project run `cargo test; echo "exit $?"`. In the triad-rs clone run `scripts/check.sh; echo "exit $?"`; it must print `ALL CHECKS PASSED` and `exit 0`. On failure, the first failing step (fmt, clippy, tests or the denylist) is printed above the exit line.
4. If docs or examples changed, also run `scripts/check-docs.sh; echo "exit $?"`.

Report what failed, what you changed, and the final exit codes.
