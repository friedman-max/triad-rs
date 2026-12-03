---
description: Add triad-rs scenarios for a command (happy path plus every declared error and event) until `check --strict` passes.
---

Load the `triad-scenarios` skill first.

Target (an aggregate or `Agg.Command`, plus any intent): $ARGUMENTS

## Steps

1. Run `cargo triad describe --json --no-schemas --aggregate <Agg>` and read the command's `emits` and `errors`.
2. Run `cargo triad query scenarios_for <Agg>.<Cmd>` to see the existing ones and their style.
3. For each declared error and event that no scenario of **this** command covers, write a scenario:
   - name it after the business intent (`"Withdrawal beyond the overdraft is rejected"`);
   - use `given` for history, `.at`/`.as_actor` before the `when` if needed, then exactly one outcome per `when`;
   - add `then_state` when the state change matters.
4. Run `cargo triad check --json --strict`. Fix failures: correct the code when the behaviour is wrong; change an expectation only when intended, and say so.
5. In the triad-rs repository run `scripts/check.sh` (exit 0). In a standalone project run `cargo triad check --strict` and `cargo test`. The snapshot test changes only if declarations or docs changed.

Report the scenarios you added and the final `check --strict` line.
