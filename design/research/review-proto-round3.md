# Review round 3: triad-rs M0 prototype (`m0-prototype` @ 8dd8a67)

I found 1 HIGH, 11 MEDIUM and 9 LOW issues. The HIGH one is a crash in `check`/`describe` that round 2's panic fix left open. Three of round 2's fixes are true as stated but created new problems. Each one is listed below.

**Checks I ran (no files modified):**
- **Stable toolchain:** fmt, clippy `-D warnings` and `cargo test --workspace` all pass, 70 tests, which matches §9 and §12.2.
- **MSRV:** the box's own cargo 1.85.1 runs `cargo test --workspace --locked --offline` green (70 tests).
- **Single-threaded:** `cargo test -p triad-core -- --test-threads=1` passes.
- **bank-triad:** `describe --json` is 14,355 bytes without schemas and 23,009 with them, matching §5.1. `check`, `check --json` and `query` give the expected output.

**Round-2 "Fixed" claims:**
- **Verified:** #7, #11, #13, #14, #15, #16, #18, #23, #24.
- **#1 (panics caught while building the model):** only partly true; see H1.
- **#2 (`.at()`/`.as_actor()` apply to the next step):** true, but placing them between `when` and `then` is a silent trap (M3), and DESIGN §7.1 still shows the old pattern (M4).
- **#3 (round trip compares `Debug`):** true, but it adds a flaky false failure for `HashMap`/`HashSet` (M1).
- **#4 (TODO names fail):** true, but it now fails any name that starts with "todo" (M2).
- **#5 (`assert_passes` is strict):** true in the code, but no test proves it (M8).

---

## HIGH

**H1. A panic in `invariants()`, `state_schema()` or a hand-written `JsonSchema` impl still crashes `check`, `describe` and `assert_passes`.**
- **Where:** `crates/triad-core/src/app.rs:36-44` wraps only `declaration()` and `scenarios()` in `catch_unwind`. `A::state_schema()` and `schema_for::<A::Id/Command/Event/Error>()` (`app.rs:87-93`) and `A::invariants()` (`app.rs:113`) run outside it, inside `App::catalog()`. `check()` calls that first (`check.rs:199`).
- **Why it matters:**
  - This is the same class of bug as R1#1 and R2#1, and the R2#1 log entry ("Model building catches panics") overstates the fix.
  - A placeholder like `fn invariants() -> Vec<Invariant<Self>> { todo!() }`, or a `todo!()` in a custom `JsonSchema` for an id newtype, is ordinary scaffolding for an agent.
  - When it happens, `check` dies with a backtrace and exit code 101. AGENTS.md rule 10 promises only 0, 1 or 2, and there is no structured output.
  - `describe` also crashes, so the agent can't inspect the model either.
- **Fix:**
  - Move the whole `model()` body, including invariants, schemas and `state_schema`, inside the existing `catch_unwind`, and report it as `spec_panicked`.
  - Widen the `SpecPanicked` doc and the §7.2 row to say "any `Aggregate`/`Spec` associated function".
  - Add a harness test with a panicking `invariants()` and one with a panicking `state_schema()`.
  - Correct the R2#1 row in the log.

## MEDIUM

**M1. The state and command round-trip check fails intermittently for any `HashMap` or `HashSet` field.**
- **Where:** `crates/triad-core/src/naming.rs:165` compares `format!("{value:?}")` with `format!("{back:?}")`. It's used for commands (`scenario.rs:320`) and state (`scenario.rs:403`).
- **Why it matters:**
  - serde rebuilds a `HashMap` with a fresh `RandomState`, so it iterates, and prints under `Debug`, in a different order.
  - Any aggregate state or command holding a `HashMap` or `HashSet` with two or more entries then fails at random with "value changed after a serde round trip (a `#[serde(skip)]` field…?)".
  - That message sends the agent looking for a bug that doesn't exist, on one of the most common state shapes in DDD (lines by SKU, members by id).
  - Events are unaffected because they compare with `PartialEq`.
  - This isn't a false green or a crash, so it isn't HIGH by your rule, but it's the most damaging new problem.
- **Fix (pick one):**
  - Compare `Debug` only when the JSON contains no objects with two or more keys.
  - Or require `PartialEq` on the state and compare typed values (the bank and ledger states already derive it). For commands, keep the JSON compare and drop the `Debug` compare.
  - Either way, add a regression test with a two-entry `HashMap` field in state.

**M2. `todo_scenario_name` is now an error that matches any name starting with "todo", whatever the case.**
- **Where:** `check.rs:479`: `to_ascii_lowercase().starts_with("todo")`.
- **Why it matters:**
  - In a to-do-list domain (the classic framework demo), "Todo item can be completed" or "Todos are archived" fails the gate with an error.
  - An agent then renames legitimate scenarios to get past the check.
- **Fix:**
  - Match only the stub marker: a case-sensitive `TODO` followed by a space, a colon or the end of the name.
  - The stub already generates `TODO <Cmd>:`.
  - Add a negative test showing that "Todo item is created" passes.

**M3. `.at()`/`.as_actor()` written between a `when` and its `then_*` silently apply to the next step.**
- **Where:** `scenario.rs:80-92`. `ctx_unused` is only reported when no later `when` follows (`scenario.rs:198`).
- **Why it matters:**
  - `.when(A).at(t).then_events(..).when(B)…` reads as "A at time t", but A runs with the old context and B gets `t`.
  - The catalog then records the context on the wrong step, so the documentation misstates what was tested.
  - `harness.rs:404-426` (`clock_and_actor_carry_forward_between_steps`) uses exactly this pattern. It asserts only step 2, and its name hides that step 1 has no context.
- **Fix:**
  - Make it a build error when `at`/`as_actor` comes after a `when` whose step has no `then_*` yet: "put `.at()` before `.when()`".
  - Rewrite that test to use the canonical placement and assert step 1's context too.
  - Add the placement rule to AGENTS.md.

**M4. DESIGN §7.1's "real code from the spike" teaches the pattern that R2#2 changed.**
- **Where:** `docs/DESIGN.md:453-455`: `.when(C::Deposit{..}).as_actor("alice").then_events(..)`.
- **Why it matters:**
  - Under the current semantics the actor applies to Withdraw, not Deposit.
  - The actual file (`examples/bank/src/account.rs:310`) places it before the `when`.
  - Agents copy doc examples.
- **Fix:** update the excerpt to match `account.rs:304-320`.

**M5. Variant completeness relies on the JSON Schema, so `#[schemars(skip)]` or `#[serde(skip)]` command variants slip past the gate.**
- **Where:** `naming.rs:35`, `check.rs:366-392`, `catalog.rs:337-348`.
- **Why it matters:**
  - A `#[schemars(skip)] Close { .. }` variant still serializes and is handled by `decide`.
  - It isn't in the schema, so it raises no `command_not_declared` or `command_without_scenario`, and `check --strict` passes.
  - This is a real false green, but it needs a deliberate hiding attribute, hence MEDIUM.
- **Fix:**
  - Add `skip`, `skip_serializing`, `other` and `#[schemars(skip/rename)]` on command/event enums to AGENTS.md rule 4 and §4.7.
  - Note the hole in §9.3 as one the M1a derive closes.

**M6. The committed `triad.model.json` has no schemas, but the planned `triad diff` (§4.6) needs them.**
- **Where:** `examples/{bank,ledger}/tests/snapshot.rs:8`; DESIGN §5.6 and T12 (`--no-schemas`) versus §4.6 ("event schema changed without a version bump → error").
- **Why it matters:**
  - Old committed models carry no event schemas to diff, so the M1c check can't work from history.
  - Today a payload change shows up only as a one-line `model_hash` diff, with no hint of what changed.
- **Fix:**
  - Commit at least the event and command schemas (or commit with schemas outright, since 23 KB is small).
  - Or reword §4.6 to say the diff needs a schema-bearing snapshot.
  - Decide before any app commits a model.

**M7. DESIGN §4.4 claims registration errors are "visible in `describe`". They aren't.**
- **Where:** `docs/DESIGN.md:145`. `Catalog` has no `registration_errors` field (`catalog.rs:16-38`), and text `describe` (`triad-cli/src/lib.rs:172-186`) prints only aggregates.
- **Why it matters:** an agent running `describe` on a duplicate registration sees nothing wrong.
- **Fix:** add `#[serde(default)] registration_errors: Vec<String>` to `Catalog` (and to the text output), or delete the claim.

**M8. R2#4 and R2#5 are fixed in the code but nothing tests them.**
- **TODO severity:** `harness.rs:471` (`todo_named_scenarios_warn_…`) only checks `has_kind(TodoScenarioName)`. It never asserts `Severity::Error`, or that a scenario whose only problem is a TODO name makes `passed == false`. Its name still says "warn".
- **Strict `assert_passes`:** `gate.rs:205-210` triggers `assert_passes` on `Bad`, which has error-level violations. No test shows that a warnings-only app (like `Warny`) makes `assert_passes` panic.
- **Fix:** add both tests and rename the first.

**M9. A test assertion that passes for the wrong reason.**
- **Where:** `harness_more.rs:200-207` accepts `UnsupportedRepresentation || DeclaredWithoutVariant || CommandNotDeclared`.
- **Why it matters:** it would still pass if schema parsing broke and produced `unsupported_representation`.
- **Fix:** assert `CommandNotDeclared` with the message containing `Undeclared`, and assert no `UnsupportedRepresentation`.

**M10. Violations about one command don't fill in the existing `command` field.**
- **Where:**
  - `command_not_declared` and command-side `declared_without_variant` (`check.rs:382-403`) set only `aggregate`.
  - `invalid_name` and `duplicate_declaration` (`check.rs:419-459`) set only `aggregate`.
- **Why it matters:**
  - An agent filtering violations by command misses them.
  - Unlike the deferred R2#8, this needs no change to the JSON shape: the `command` field already exists.
- **Fix:** call `.command(variant)` where the subject is a command.

**M11. `command_not_declared` and `event_not_declared` carry no stub.**
- **Where:** `check.rs:382-392`.
- **Why it matters:**
  - The agent's next edit is mechanical.
  - `command_without_scenario` already proves that stubs work.
- **Fix:** attach `.command(CommandDecl::new("Close").doc("").emits([/* */]).errors([/* */]))`, and `.event(EventDecl::new("X"))` for events.

## LOW

**L1. A misleading comment about the clock.**
- **Where:** `scenario.rs:97` says "the clock never goes back".
- **Why it matters:** `.at(1000)…at(500)` is accepted without complaint.
- **Fix:** enforce a monotonic clock as a build error, or fix the comment.

**L2. A later step can't drop the actor.**
- **Where:** context carries forward and there's no `.anonymous()`.
- **Why it matters:** "an anonymous call after an authenticated one is rejected" can't be written in one scenario.
- **Fix:** add `.as_anonymous()`.

**L3. A command declared without an enum variant gets an uncompilable stub.**
- **Where:** `check.rs:532`. The test enshrines it at `gate.rs:399`.
- **Why it matters:** it also gets a `command_without_scenario` violation whose stub (`Cmd::Phantom`) can't compile, which is noise.
- **Fix:** skip `command_without_scenario` and its stub for names that have no variant.

**L4. The external-tagging hint is repeated.**
- **Where:** `scenario.rs:373-377` pushes `UNNAMED_HINT` once per emitted event.
- **Why it matters:** a step emitting 10 events repeats the same paragraph 10 times.
- **Fix:** add it once per step.

**L5. Text `describe` hides why an aggregate looks empty.**
- **Where:** `triad-cli/src/lib.rs:172-186`.
- **Why it matters:** a `spec_panicked` aggregate shows up with no commands and no explanation.
- **Fix:** print `build_error` when it's set.

**L6. Thread-local test isolation depends on test order.**
- **Where:**
  - `harness.rs:405`, `step_clocks` (`harness.rs:551`) and `harness.rs:455` set `SCENARIOS`/`DECL` without restoring them.
  - `harness_more.rs:163-171` resets `BAD_INITIAL` only if `run` returns.
- **Why it matters:** single-threaded runs pass today only because of alphabetical order.
- **Fix:** add a guard that resets all thread-locals on drop.

**L7. Smaller doc drift.**
- **§7.3:** the "real output" shows `next: cargo run -q -p bank-triad …` and `gate.rs:127`. That test's app is `App::new("t")` with no runner, so it actually prints `t-triad`, and the scenario is at line 137.
- **§9.3 (line 1022):** says error completeness is "checked by code only". It's actually a variant-count heuristic.
- **§11 (line 1197):** lists the ledger example under M1b. It's in M0 (T15).
- **State round-trip message:** says "(needed for StateStored)" but fires for event-sourced aggregates too.

**L8. Every snapshot churns on a version bump.**
- **Where:** the snapshot includes `generator: "triad-rs 0.0.1"`.
- **Why it matters:** each framework version bump makes every app's committed `triad.model.json` stale even when the model is unchanged.
- **Fix:** blank `generator` in `without_locations()`.

**L9. The snapshot test gives no diff.**
- **Where:** `snapshot.rs` uses `assert!(expected == actual)`.
- **Why it matters:** combined with M6, the agent can't see what changed.
- **Fix:** print the first differing line, or use `assert_eq!` on lines.

---

**DESIGN §12 and the acceptance criteria:**
- T1–T15 are implemented. T14 is still unrun, as acknowledged.
- AC1–AC8 hold. 70 tests are confirmed, and the MSRV claim is confirmed on 1.85.1 with `--locked`.
- The reword of AC3/AC4 ("an aggregate like `Account`") promised in R2#26 still hasn't been made.

The review summary is also saved at `/home/box/.claude/plans/review-the-rust-prototype-fluffy-feigenbaum.md`.

HIGH-SEVERITY ISSUES: 1
