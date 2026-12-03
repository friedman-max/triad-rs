# Review of the triad-rs M0 prototype (branch `m0-prototype`) against docs/DESIGN.md

**What I ran, without changing any repo files:**
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` all pass on rustc 1.100.1. There are 26 tests; the docs say 25.
- The full suite also passes with `--locked` on the system's rustc 1.85.1, so the MSRV claim holds today. I built that run in `/tmp/triad-msrv-target`.
- `bank-triad check --strict` prints PASS, and `describe --jsno` exits 2.
- The plan file `/home/box/.claude/plans/review-the-rust-prototype-vast-sparkle.md` holds a condensed copy of this list.

## HIGH

1. **A panic in user code aborts the whole gate with no structured output.**
   - **Where:** `crates/triad-core/src/scenario.rs:202,299-300,335`, `app.rs:515,588`. Nothing in the code catches panics.
   - **Why it matters:** `decide`, `evolve`, invariant functions, `then_state` closures and `Spec::scenarios()` all run unguarded. One panic kills `check --json`, `describe` and `assert_passes` with a backtrace. The other scenarios go unreported, and the JSON context that §4.4 and §7.3 promise is never printed.
   - **Example in the repo:** an arithmetic overflow is the most common bug in `decide`/`evolve`, and the ledger example has one. `examples/ledger/src/lib.rs:94-95` uses `self.total_cents += amount_cents` on an unbounded `i64` from the command. It panics in debug builds, which also breaks the "`evolve` is total" rule in §4.2.
   - **Fix:**
     - Wrap each scenario run, and each catalog `scenarios()` call, in `std::panic::catch_unwind(AssertUnwindSafe(..))`.
     - Turn a panic into a `scenario_failed` violation (or a new `scenario_panicked` kind) carrying the panic message, the step index and the usual context.
     - Use `checked_add`/`saturating_add` in the ledger.

2. **The harness's run-time checks have almost no negative tests.**
   - **Where:** `crates/triad-core/tests/gate.rs`. Every test aggregate uses the `Never` error type, which is never returned, so the whole error branch (`scenario.rs:354-373`) is untested.
   - **These checks have zero tests:**
     - `error X is not declared` and `returned X but declares errors`
     - `duplicate_error_code`, which is a published violation kind
     - `then_error` with a wrong error code
     - the determinism failure
     - the round-trip failures (`given` events, commands, emitted events, state)
     - contradictory expectations
     - a step with no expectation; a `then_*` call before `when`; a scenario with no `when`
     - invariant violations in `given` and after emitted events
     - a `then_state_eq` mismatch
     - the step prefix in multi-step scenarios
     - `UNNAMED_HINT`, which item 9 shows is never reached
     - `error_never_exercised`
   - **Why it matters:** T8 claims "negative tests", but they cover only the static half of the gate. A regression in any of the checks above would leave the gate green.
   - **Fix:** add a table-driven `gate.rs` with one aggregate that actually returns errors, and one test per failure string or violation kind. Assert on `kind`, and on a stable substring of each failure.

## MEDIUM

3. **Strict mode measures coverage per aggregate, not per command.**
   - **Where:** `check.rs:392-451`.
   - **Why it matters:** `errors_observed` is keyed `Agg/code` and `events_emitted` is keyed `Agg.Event`. If `Withdraw` declares `account.amount_too_large` and only a `Deposit` scenario triggers that error, `--strict` still passes. The bank test named `strict_mode_also_passes_so_every_error_and_event_is_exercised` overstates what strict mode checks.
   - **Fix:** record `(command, code)` and `(command, event)` pairs in `ScenarioResult`. Add warnings `command_error_never_exercised` and `command_emit_never_observed`.

4. **The "to-do list" ignores enum variants that are missing from `declaration()`.**
   - **Where:** `catalog.rs:291-320`; `AGENTS.md:15` calls `query uncovered_commands` "your to-do list".
   - **What happens:** add a `Close` variant without declaring it, and `uncovered_commands` returns `[]` while `describe` prints `scenario coverage: 3/3`. Only `check` catches it.
   - **Fix:** in `compute_coverage`, read the variant names from the schemas (`schema_variant_names`). List undeclared variants under `uncovered_commands`, or under a new `undeclared_variants` field.

5. **An aggregate that is never registered, or an app with nothing registered, passes the gate.**
   - **Where:** `check.rs:156`, `app.rs:602`.
   - **What happens:** an agent writes an aggregate with its `Spec`, forgets `.aggregate::<X>()`, and everything is green. Its scenarios never run. `App::new("x")` with nothing registered passes with 0 scenarios.
   - **Fix:**
     - Fail when there are zero aggregates, and when an aggregate has zero scenarios.
     - Provide `triad_core::assert_spec_passes::<A>()` for per-aggregate tests.
     - Note the gap in §9.3 until the derive or an inventory exists.

6. **Error-enum completeness is not checked at all.**
   - **Where:** `aggregate.rs:320`; DESIGN.md:482 says error variants are "checked by code".
   - **Why it matters:** in practice, a `decide` branch with no scenario can return a code that is not declared, and the gate stays green. §4.8 makes this a production failure (`triad.undeclared_behaviour`).
   - **Fix:**
     - Add a required `fn codes() -> &'static [&'static str]` to `DomainError` (or `Aggregate::error_codes()`) and compare it with the declaration.
     - At minimum, warn when the number of variants in the error schema differs from the number of declared codes.
     - Reword §7.2 and §9.3.

7. **A step with only `then_state` counts as coverage.**
   - **Where:** `scenario.rs:281,394-432`.
   - **What happens:** `.when(C::Withdraw{..}).then_state("ok", |_| true)` covers the command and passes, and the emitted events are never asserted.
   - **Fix:** require at least one outcome expectation per step (`then_events`, `then_no_events` or `then_error`). Keep `then_state*` as an extra check only.

8. **The determinism check is overclaimed.**
   - **Where:** `scenario.rs:299-307` vs DESIGN.md:462 ("a `decide` that reads a clock or RNG fails").
   - **Why it matters:** two back-to-back calls in the same millisecond or second return equal clock values, so the check is probabilistic. It reliably catches only counters, interior mutability and RNG.
   - **Fix:** reword the doc ("may detect"). Defer the real fix to the `check --lints` grep and the sim.

9. **An internally tagged unit variant is named after its tag key.**
   - **Where:** `naming.rs:406-412`. `{"type":"Inc"}` is a one-key map, so `variant_name` returns `"type"`.
   - **Why it matters:**
     - The scenario then fails with "command `type` is not declared", which invites an agent to declare a command called `type`.
     - `gate.rs:268-281` passes only because the "not declared" message happens to contain "external tagging". `UNNAMED_HINT` is never reached.
     - An externally tagged newtype variant with a `String` payload serializes to the same shape, so the value alone cannot tell them apart.
   - **Fix:** validate the name against `schema_variant_names(schema_for::<A::Command>())`. If it is not in the set, emit `UNNAMED_HINT`. Assert the exact message in the test.

10. **Duplicate `CommandDecl`/`EventDecl` entries go undetected.**
    - **Where:** `scenario.rs:289` (`find` picks the first), `check.rs:282-283` (a `BTreeSet` hides duplicates).
    - **What happens:** the second declaration's `emits`/`errors` are silently ignored by the harness but still appear in the catalog, and coverage counts the command twice.
    - **Fix:** add a `duplicate_declaration` violation.

11. **The scenario stub contradicts AGENTS.md and doesn't compile for most variants.**
    - **Where:** `check.rs:361-366`.
    - **Problems:**
      - It emits `Scenario::new(..)`, while AGENTS.md rule 6 and §7.1 say `Self::scenario(..)`.
      - It always uses struct-variant syntax (`Ty::Cmd { .. }`), which is wrong for unit and tuple variants.
      - Its `"TODO: …"` name passes the gate if the agent forgets to rename it.
    - **Fix:**
      - Emit `Self::scenario(..)`.
      - Pick the syntax from the variant's schema shape (string const → unit; object → struct).
      - Warn on scenario names starting with `TODO`.

12. **Several CLI paths are not strict, despite §5.4 ("silently ignoring is how a check passes").**
    - **Where:** `crates/triad-cli/src/lib.rs`. I confirmed each of these by running the binary:
      - `query scenarios_for Account.withdraw`, `Nope.X` and `Account.Withdraw.Extra` all return `[]` with exit 0 (`:218-223`).
      - `describe --aggregate Account --aggregate Nope` silently uses the first value (`:85-90`).
      - `help extra junk` exits 0 (`:66`).
    - **Fix:**
      - Return an error for an unknown aggregate or command; hint with the closest name.
      - Reject a repeated value flag.
      - Run `parse(rest, &[], &[], 0)` for `help`.

13. **The `Aggregate::Id` bounds are incomplete, though §4.2 says bounds are "decided now".**
    - **Where:** `aggregate.rs:298-306`.
    - **Why it matters:** `FromStr` has no bound on `Err`, so the M1b `execute_json` cannot report why an id failed to parse. There is also no `Debug + Eq + Hash`, which caches, idempotency keys and logs will need. Adding bounds later breaks every user.
    - **Fix:** `type Id: Clone + Debug + Eq + Hash + Display + FromStr<Err: Display> + …`. The associated-type-bound syntax is stable since 1.79.

14. **§4.7 says "these rules are enforced by `check` in M0", but two are not.**
    - **Where:** `check.rs:309-341`.
    - **Not enforced:**
      - PascalCase for aggregate, command and event names. `NAME = "Acc.ount"` breaks the `Agg.Cmd` keys and the `scenarios_for` parsing.
      - The reserved `triad.*` error-code namespace.
    - **Fix:** add `invalid_name` and `reserved_error_code` violations, or drop the claims from §4.7.

15. **DESIGN.md sends agents to a directory that doesn't exist.**
    - **Where:** DESIGN.md:14, 683-687, 1164, 1201-1203, 1229.
    - **What it says:** "open `docs/spike/` … `cd docs/spike && scripts/check.sh`", and that "the files under `docs/spike/` are the source of truth". There is no `docs/spike` on this branch.
    - **Fix:** after T13, point these at the root `crates/` and `examples/`, and update the test count (26) and the lockfile line (25 packages, 6 workspace members).

16. **The acceptance-criteria tests are weaker than §12.2 claims.**
    - AC3: `gate.rs:84-97` uses `Counter`, not `Account.Withdraw`, and never asserts that `stub` is present.
    - AC6: `gate.rs:147-157` checks 4 of the ~13 required context fields. `scenario`, `source`, `given`, `failures`, and `steps[].detail.{declaration, expected, actual, state_before, state_after}` are not asserted.
    - AC7: "bank does not depend on triad-cli" is not checked. The denylist has no `triad-cli`.
    - AC8: exit code 2 and the usage text from `run()` are untested; `cli.rs:277-286` checks only that `execute` returns `Err`. The exit-1 path of the CLI is untested too, because only the passing bank app is used.
    - **Fix:** assert each field, add `triad-cli` to the denylist, and test the failing `Output.exit` with `Bad`.

17. **`scripts/check.sh` has denylist false greens.**
    - **Where:** `scripts/check.sh:10-17`.
    - **Problems:**
      - With `set -o pipefail` inside an `if`, a failing `cargo tree` (a typo'd or renamed crate in `DOMAIN_CRATES`) reads as "no match" and passes.
      - `DOMAIN_CRATES` is a hardcoded list, so a new domain crate is silently skipped.
      - `^futures ` misses `futures-util`/`futures-core`, and `async-trait`, `smol`, `mio`, `ureq` and others are missing entirely.
    - **Fix:**
      - Capture the `cargo tree` output first and fail if the command fails.
      - Derive the crate list from `cargo metadata` (all workspace members except `*-triad` and `triad-cli`).
      - Use `^(tokio|futures|async-|…)[a-z_-]* ` style patterns.

18. **The ledger example is a weak second example.**
    - **Where:** `examples/ledger/src/lib.rs`.
    - **Problems:**
      - `evolve` is not total (`:91-97`, item 1).
      - The scenario "Recording an entry updates the total" (`:145-148`) never asserts the total.
      - There is no `then_state_eq`, no committed `triad.model.json`, no CLI test, and nothing tests StateStored specifically. AGENTS.md rule 7 mentions only the bank.
    - **Fix:**
      - Add `then_state_eq(&Ledger{entries:2,total_cents:3})`.
      - Use saturating arithmetic.
      - Add a snapshot and a CLI smoke test for `ledger-triad`.

## LOW

19. **`model_hash` is canonical only if no crate in the user's dependency graph enables `serde_json/preserve_order`** (`catalog.rs:322-346`). Cargo feature unification can flip the key order and change the hash with no model change. Fix: sort `Value` maps recursively before hashing.
20. **The MSRV can drift unnoticed.** `Cargo.toml:2` sets `resolver = "2"`, which turns off the MSRV-aware resolver that edition 2024 would otherwise use. CI (`check.yml:10`) only tests `stable`. Fix: remove the line (or set `resolver = "3"`), and add a CI job on the 1.85 toolchain running `--locked`.
21. **§5.1 overstates tolerance of missing fields.** It says "every catalog struct tolerates missing optional fields", but most fields lack `#[serde(default)]` (e.g. `CommandModel.*`, `ScenarioModel.kind`, `Catalog.coverage`/`resources`), and `catalog_version` is never validated. Fix: add defaults, or reword the doc.
22. **`check --json` lists every passing scenario** (`check.rs:149`), contradicting "passing scenarios add nothing to `check --json`" (DESIGN.md:490). Output grows linearly. Fix: keep only failures by default, or add `--all-results`.
23. **The step context resets on every `when`** (`scenario.rs:64-89`). `.when(A).at(1000).when(B)` runs B at time 0, so the clock goes backwards. `.given(..)` after `.when(..)` is silently accepted, and an empty scenario name is allowed. Fix: carry the context forward and record a build error for `given` after `when`.
24. **The `ScenarioFailed` violation names the first step's command** (`check.rs:179-181`), not the failing step's.
25. **Text output uses Rust `Debug` names** (`Error CommandWithoutScenario`, `[EventSourced]`) instead of the published snake_case kinds (`triad-cli/src/lib.rs:157,185`). Agents that grep the text for `command_without_scenario` miss.
26. **After an invariant break on an emitted event, `state` is left partly evolved** (`scenario.rs:334-352`). This produces confusing follow-on failures in later expectations and steps.
27. **Two schema-heuristic edge cases** (`naming.rs:423-454`): a zero-variant command enum returns `None` and is reported as `unsupported_representation`; an untagged enum of single-field structs is misread as externally tagged, using field names as variant names.
28. **Some violations lack location fields, and serialization failures are masked.** `DuplicateErrorCode` and `ErrorNeverExercised` have no `aggregate`/`source` (`check.rs:382-388,423-431`). `to_json(..).unwrap_or(Null)` (`scenario.rs:472-474`) hides serialization failures; in the determinism check `Null == Null` passes.
29. **`CommandDecl::emits`/`errors` replace instead of extending** (`aggregate.rs:175-183`), and accept only arrays, not `&[&str]` from shared consts.
30. **`Scenario` is not `Send`** because it holds a `Box<dyn Fn(&A) -> bool>` (`scenario.rs:20`). That blocks running scenarios in parallel in M1a. Fix: require `+ Send + Sync`.
31. **Some §9 numbers are stale** (DESIGN.md:687): "25 tests pass" (now 26) and "23 packages incl. 4 workspace members" (now 25 and 6).

HIGH-SEVERITY ISSUES: 2
