---
name: triad-scenarios
description: Use when writing or fixing triad-rs scenarios (`Self::scenario(..).given(..).when(..).then_events/then_error/then_no_events/then_state`), when `check` reports command_without_scenario, scenario_failed, error_never_exercised, event_never_emitted, command_error_never_exercised or todo_scenario_name, or when a test using `triad_core::assert_passes` fails.
---

# Scenarios and the gate

A scenario is an executable example. Each `when` runs `decide` on the current state; every `when` needs an outcome.

```rust
impl Spec for Task {
    fn scenarios() -> Vec<Scenario<Self>> {
        use TaskCommand as C;
        use TaskEvent as E;
        vec![
            Self::scenario("Complete records when it happened")
                .given([created("Buy milk")])            // history (invariants checked per event)
                .at(1_700_000_000_000)                   // ctx.now_ms for the following whens
                .when(C::Complete)
                .then_events([E::Completed { at_ms: 1_700_000_000_000 }])
                .then_state("done with a time", |t| t.status == Status::Done),
            Self::scenario("Completing twice is rejected")
                .given([created("Buy milk"), E::Completed { at_ms: 1 }])
                .when(C::Complete)
                .then_error("task.already_done"),
        ]
    }
}
```

| Method | Notes |
|---|---|
| `Self::scenario("name")` | Always use this, never `Scenario::new`, so the source line is recorded. Names are unique per aggregate |
| `.given([events])` | Optional history |
| `.at(ms)`, `.as_actor("id")` | Put these **before** the `when` they affect; they carry forward to later steps |
| `.when(cmd)` | Several `when`s may be chained (a lifecycle) |
| `.then_events([..])` / `.then_no_events()` / `.then_error("code")` | **Outcome** (exactly one per `when`) |
| `.then_state("label", pred)` / `.then_state_eq(&state)` | Extra checks, not outcomes |

Helpers that **build scenarios** need `#[track_caller]`. Helpers that build events (`fn created(..) -> TaskEvent`) do not.

## Coverage rules

**Errors** (fail always):

- every declared command has at least one scenario;
- no `TODO…` names remain;
- every scenario passes.

**Warnings** (fail in `--strict` and in `assert_passes`):

- every declared error is returned, and every declared event is emitted, by some scenario;
- per command (`command_error_never_exercised` / `command_emit_never_observed`): each command's declared errors and events appear in **that command's** scenarios.

Strategy: for each command, write one happy path and one scenario per declared error. The command's entry in `describe --json --no-schemas` lists them (`emits` and `errors`).

## The loop

```sh
cargo triad query uncovered_commands     # [] when done
cargo triad query scenarios_for Agg.Cmd   # copy the local style
cargo triad check --json --strict         # violations[] with kind, source, stub
```

`command_without_scenario` comes with a stub. Paste it, fill it in, and **rename it** from `TODO …`.

## Reading a failure

- **CLI:** `scenario_failed` carries `scenario`, `source` (file:line) and `message`, for example `expected events [Created { title: "Buy milk " }], got [Created { title: "Buy milk" }]`.
- **`cargo test`:** `assert_passes` panics with JSON. It contains `failing_scenarios[]` with `given`, `state_before`, `steps[].detail` (`command`, `ctx`, `declaration`, `expected`, `actual`), `failures[]` and a `next` command.

Fix the code if the behaviour is wrong. Change the expectation only if the intended behaviour changed, and say so in your summary.

A panic in `decide` or `evolve` is reported as a failed scenario, and it is still a bug.

## Tests that wire it up

```rust
// examples/<app>/tests/spec.rs
#[test]
fn spec() { triad_core::assert_passes(&my_app::app()); }  // strict
```

After any intended model change, regenerate a committed snapshot with `TRIAD_UPDATE=1 cargo test -p <app> --test snapshot` when that test exists (it refuses a breaking event change unless `TRIAD_ACCEPT_BREAKING=1`). Then, in the triad-rs repository, `scripts/check.sh`; in a standalone project, `cargo test` and `cargo triad check --strict`.
