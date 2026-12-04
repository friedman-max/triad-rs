# triad-rs M0 review, round 2 (branch `m0-prototype`)

I ran `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`. All pass: 58 tests, plus one ignored doctest. The suite also passes on rustc 1.85.1 with `--locked`, but only after setting `RUSTC=/usr/bin/rustc` (see #11). `bank-triad check --strict` and `ledger-triad check --strict` both print PASS. I changed no files except the plan file.

**Round-1 "Fixed" claims that are false or incomplete:** #1 (also affects `check`, not just `describe`), #2 (header claims every failure string is tested; about 10 are not), #3 (`command_emit_never_observed` has no test), #11 (the stub's name avoids the TODO warning), #12 (`describe --aggregate` doesn't list valid names), #20 (the MSRV job probably runs stable), #23 (the clock now leaks backwards into the previous step).

## HIGH

**1. A panic in `Spec::scenarios()` or `declaration()` still crashes `check` and `assert_passes`.** The round-1 #1 fix only works for `describe` in the log's telling, and doesn't work for `check` at all.
- **Where:** `check.rs:181` calls `app.catalog()` before `app.run_all()`. `catalog()` goes through `Entry::model` (`app.rs:37-38`), which calls `A::declaration()` and `A::scenarios()` with no `catch_unwind`.
- **Effect:** the `catch_unwind(A::scenarios)` at `app.rs:114` can never be reached from `check`. Something as ordinary as `nz(0)` in a scenario helper (`account.rs:276` uses `.expect`) makes `check --json` exit 101 with no JSON. That breaks AGENTS rule 10 (exit codes 0/1/2). REVIEW-LOG #1 says only `describe` is affected, which is wrong.
- **Fix:** run `scenarios()` and `declaration()` under `catch_unwind` inside `Registered::model` and return `Result<AggregateModel, String>`. `App::catalog` turns an `Err` into a registration-error-style entry (or a new `spec_panicked` kind), and `check` reports it as a violation. Call `scenarios()` once and use the result for both the model and the run.
- **Test:** a `Probe` whose scenarios are `|| panic!("x")` must give `passed == false` with a structured violation.

**2. `.at()` / `.as_actor()` written after a step's `then_*` silently changes the previous step's clock or actor.**
- **Where:** `ctx_mut` (`scenario.rs:145-150`) always picks `steps.last_mut()`.
- **Effect:** in `.when(Open).then_events(..).at(1_000).when(Withdraw).then_error("x.expired")`, `Open` runs at t=1000, not t=0, and `Withdraw` inherits 1000. For any time-dependent `decide`, the scenario tests something other than what it reads as. It can pass green.
- **Why the API invites this:** for the first step, writing `.at()` before `.when()` works (it sets the default context), so authors learn "clock goes before `when`".
- **Round-1 #23 is only half fixed:** carry-forward was added, but round 1's own example `.when(A).at(1000).when(B)` now rewrites A's clock as well.
- **Test gap:** `clock_and_actor_carry_forward_between_steps` (`harness.rs:401`) only checks step 2.
- **Fix:** keep a `pending_ctx`. `at`/`as_actor` before a `when`, or after the current step already has expectations, apply to the *next* step. Alternatively, record a build error when they are called after `then_*`.
- **Test:** assert that `steps[0].ctx.is_none()` in the pattern above.

## MEDIUM

**3. The state and command round-trip checks can't see the data loss they exist to catch.**
- **Where:** `round_trip_json` (`naming.rs:152-165`), used at `scenario.rs:313` and `:396`.
- **Effect:** it compares serialize → deserialize → serialize JSON. A `#[serde(skip)]` (or `skip_serializing_if` + default) field on the state drops out on both sides, so the check passes. That is exactly how a StateStored row silently loses data, even though the failure message says "needed for StateStored". Commands have the same problem (a skipped field can't be set by M1b `execute_json`).
- **Fix:** both `Aggregate` and `Command` are `Debug`, so also compare `format!("{:?}")` of the original and the deserialized value. Add tests for both failure strings; neither is tested today.

**4. The stub for an uncovered command avoids `todo_scenario_name`, and for unit variants it can pass green unedited.**
- **Where:** `check.rs:523` names the stub `"{cmd} <describe the behaviour>"`, but the warning (`check.rs:447`) only fires on names starting with `TODO`.
- **Effect:** for a unit variant, the pasted stub `.given([]).when(Cmd::X).then_events([])` compiles. If `decide` falls into a catch-all `Ok(vec![])`, the gate goes green and nothing warns. Round-1 #11 ("`todo_scenario_name` warns on stubs") isn't true for the framework's own stub.
- **Fix:** name the stub `"TODO {cmd}: describe the behaviour"`, and make `TodoScenarioName` an error, or at least fail `assert_passes`.

**5. The documented one-line gate is lenient, so warnings never reach the agent's main loop.**
- **Where:** `assert_passes` (`check.rs:674-675`) uses `CheckOptions::default()`.
- **Effect:** TODO names, `error_declaration_mismatch`, and unexercised errors and events pass `cargo test`. That loop is the one DESIGN §5 calls "the M0 win". Even the bank needs a hand-written second test (`examples/bank/tests/spec.rs:12`) to get strict mode.
- **Fix:** add `assert_passes_strict(&App)` (or `assert_passes_with(&App, CheckOptions)`) and use it in the §7.2 one-liner and in AGENTS.md.

**6. `harness.rs` doesn't test everything it says it tests.**
- **Where:** the header (`harness.rs:1-3`) says "every failure string and violation kind the harness can produce is provoked here".
- **Never tested:**
  - "state does not round-trip" and "command does not round-trip"
  - "initial state violates invariant"
  - "state expectation needs success"
  - "expected no events, got error" and "expected events …, got error"
  - a step command missing from `declaration()` ("is not declared in")
  - an emitted event that isn't declared
  - the "cannot determine the variant name" hint (`UNNAMED_HINT`) for events
  - `unsupported_representation` for the event enum
- **No test at all:** `ViolationKind::CommandEmitNeverObserved` (round-1 #3 claimed both new warnings).
- **Fix:** add one test per string or kind, and keep a list-based test that fails when a new `ViolationKind` has no test.

**7. Flaky test caused by shared global state.**
- **Where:** `static FLIP: AtomicU32` (`harness.rs:60,85`) is shared across threads.
- **Effect:** `cover_rest()` runs the `flip` scenario in three tests that run in parallel with `nondeterministic_decide_is_reported` (`:229`). If another thread increments `FLIP` between the two `decide` calls, both calls see the same parity, the outcomes match, and the test fails.
- **Fix:** make it a `thread_local!` `Cell<u32>`, like `SCENARIOS` and `DECL`.

**8. Violations don't carry structured subject fields, so agents have to parse prose.**
- **No `command` field** on `command_not_declared`, `declared_without_variant`, `invalid_name` or `duplicate_declaration` (`check.rs:351-371, 387-396, 420-426`).
- **Event or error code only in the message** for `event_not_declared`, `event_never_emitted`, `error_never_exercised`, `invalid_error_code`, `reserved_error_code` and `duplicate_error_code` (`:596-605, 655-664`).
- **`source` is always `None`** on declaration-level violations, even though `registered_at` is known.
- **Tests lock this in:** they check `message.contains(..)` (`gate.rs:377-388`).
- **Fix:** add `event: Option<String>` and `code: Option<String>`, fill in `command`, set `source` to the registration location, and have tests assert the fields.

**9. `query uncovered_commands` mixes lookup keys and prose.**
- **Where:** `catalog.rs:261-270` returns entries like `"Probe.Noop (enum variant missing from declaration())"`, and a test asserts that exact string (`harness.rs:460`).
- **Effect:** an agent that splits on `.` to get the command name gets `Noop (enum variant missing …`.
- **Fix:** return objects like `[{ "entry": "Probe.Noop", "reason": "not_declared" | "no_scenario" }]`, or two separate arrays.

**10. AGENTS rule 1 (pure, synchronous domain crates) is only enforced through dependency names.**
- **Where:** `scripts/check.sh:23`.
- **Not caught:** `std::time::SystemTime::now`, `Instant::now`, `std::fs`, `std::net`, `std::thread::spawn`, `std::env::var` inside `decide`. The denylist also leaves out `rand`, `getrandom`, `uuid` and `chrono`.
- **Doc problem:** DESIGN §7.1 (`DESIGN.md:462`) calls "the `check --lints` grep" "the real defence". It doesn't exist, and §13 doesn't schedule it.
- **Fix:** add a `clippy.toml` with `disallowed-methods`/`disallowed-types` for domain crates (`check.sh` already runs clippy with `-D warnings`), extend `DENY`, and either schedule `--lints` in M1a or reword §7.1.

**11. The MSRV CI job probably builds with stable, not 1.85.**
- **Where:** `rust-toolchain.toml` sets `channel = "stable"`; `.github/workflows/check.yml:24-28` uses `dtolnay/rust-toolchain@1.85.0`.
- **Why:** in rustup, a toolchain file outranks the `rustup default` that the action sets, so `cargo test` would resolve to stable. I saw this locally: system cargo 1.85.1 picked up the rustup `rustc` proxy, which follows the toolchain file. The build only ran on 1.85.1 once I set `RUSTC=/usr/bin/rustc`. So the round-1 #20 local check didn't exercise the CI setup.
- **Caveat:** I haven't checked the action's source to confirm it doesn't override this; the `rustc --version` step below settles it.
- **Fix:** use `cargo +1.85.0 test --workspace --locked`, or set `env: RUSTUP_TOOLCHAIN: "1.85.0"`, and add a `rustc --version` step.

**12. The §7.2 table of violation kinds is incomplete.**
- **Where:** `DESIGN.md:470-480` calls the kinds "a closed, published enum" but lists 14 of 22.
- **Missing:** `no_aggregates`, `aggregate_without_scenarios`, `duplicate_declaration`, `invalid_name`, `reserved_error_code`, `todo_scenario_name`, `command_error_never_exercised`, `command_emit_never_observed`. `error_declaration_mismatch` appears only in prose.
- **Knock-on:** §12 T5 ("the violation kinds of §7.2") is ✅ against a stale table.
- **Fix:** add the rows, plus a test that greps DESIGN.md for each kind's serde name.

**13. The flagship example's `decide` isn't total.**
- **Where:** `account.rs:170` computes `self.balance_cents + self.overdraft_limit_i64()`, where `overdraft_limit_i64` returns `i64::MAX` for large limits (`:271`).
- **Repro:** `given([Opened{overdraft_limit_cents: u64::MAX}, Deposited{1}]).when(Withdraw{1})` panics with "attempt to add with overflow" in debug. In release it wraps and returns a wrong `InsufficientFunds`.
- **Why invariants don't catch it:** neither invariant bounds the overdraft limit, so `replay_checked` accepts that history.
- **Fix:** use `checked_add`/`saturating_add`, add an `overdraft_within_max` invariant, and extend AGENTS rule 9 from `evolve` to `decide`. Agents copy this file.

**14. The default `next` hint never works.**
- **Where:** `DEFAULT_RUNNER = "cargo run -q --bin triad --"` (`app.rs:16`), shown again in the §7.3 example (`DESIGN.md:502`).
- **Why:** the per-app binaries are named `bank-triad` and `ledger-triad` (there is no `[[bin]] name = "triad"`). §5.4 itself says `--bin triad` is ambiguous.
- **Fix:** default to `cargo run -q -p {app}-triad --`, or emit a `next` that says to set `App::runner`.

## LOW

15. **`describe --aggregate Nope` doesn't name the valid aggregates** (`triad-cli/src/lib.rs:150-152`); the test only checks `is_err()` (`cli.rs:31`). Round-1 #12 claims it does.
16. **CLI leniency:** `check --all-results` without `--json` is silently ignored (`lib.rs:185-199`), against the §5.4 rule that silently ignored flags are how a check falsely passes. `--aggregate=X` fails with "unknown flag" and no hint.
17. **API stability:**
    - `ViolationKind` and `CheckOptions` aren't `#[non_exhaustive]` (`check.rs:15-34`). Round 1 added 8 kinds, and each addition breaks exhaustive matches and struct literals for Rust users.
    - `CheckReport`, `Violation` and `ScenarioResult` aren't `Deserialize`, but the M1c shim has to parse `check --json`.
18. **The snapshot test turns into a writer if `TRIAD_UPDATE` is set** (`examples/*/tests/snapshot.rs:12-15`), so a leaked env var in CI is a permanent pass. Refuse when `CI` is set, or `unset TRIAD_UPDATE` in `check.sh`.
19. **DESIGN drift:**
    - §5.1 says "actually emitted … values unchanged", but its hash `a439da156be8c9a4` differs from the actual `884fa0dd74f57143`, and its `coverage` has no `undeclared_variants` (`DESIGN.md:210, 311-315`).
    - §14 says bank ≈ 17 KB; §5.1 and actual are 14 KB (`:1268`).
    - §9.1, titled "Verified M0 code", shows old `Id` bounds (`Clone + Display + FromStr`) and a broken `impl Ctx\n}` (`:701-723`).
    - §11 says the denylist covers only triad-core, ledger is M1b, and triad-core holds `Resource` (`:1174, 1190, 1197`). None of that is current.
    - The §5.4 CLI table lacks `--no-locations` and `--all-results` (`:378-379`).
    - `scenario.rs:34` rustdoc and §7.4 say to use `Scenario::new`, against AGENTS rule 6.
    - §4.7 says `#[serde(rename)]` changes names consistently, but `rename_all = "snake_case"` is rejected as `invalid_name`.
20. **Invariant ids aren't checked for uniqueness or format,** although they are "stable ids" used in violations and `InvariantViolation` (`aggregate.rs:62-69`).
21. **`ErrorDecl::http` accepts any `u16`** (200, 999), and `EventDecl::version(0)` is accepted (`aggregate.rs:159-189`). Restrict to 400–599 and ≥ 1.
22. **The error-enum completeness check is skipped silently** when the error schema isn't an enum (unit struct, internally tagged) (`check.rs:296`). Report that the check could not run.
23. **`#[allow(clippy::too_many_arguments)]`** (`scenario.rs:301`) should be `#[expect(..)]` (stable since 1.81), or bundle the arguments into a `StepRun` struct.
24. **The TODO-name check is case-sensitive** (`check.rs:447`), so `todo:` and `Todo` get through.
25. **Panic noise:** every caught panic still prints the default panic hook to stderr, mixed into text `check` output. Swap in a quiet hook while `check` runs.
26. **§12.2 AC3/AC4 are tested on toy aggregates,** not the bank: AC3 uses `Counter.Reset` rather than `Account.Withdraw`, and AC4 uses `Drift` rather than `AccountCommand::Close`. Either reword the criteria or add bank-based tests (for example, a filtered `Spec` wrapper).

HIGH-SEVERITY ISSUES: 2
