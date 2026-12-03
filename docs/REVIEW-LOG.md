# Review log — M0 prototype

Reviewer: Claude Code (Opus, `--effort high`, plan mode, read-only) against `docs/DESIGN.md`. Each round's full
review text is kept in `docs/research/` (`review-proto-roundN.md`). "Fixed" means a commit on `m0-prototype`
with `scripts/check.sh` green. Item numbers are the reviewer's.

## Round 1 — 31 issues (2 high, 16 medium, 13 low)

| # | Sev | Issue | Outcome |
|---|-----|-------|---------|
| 1 | HIGH | Panic in user code aborts the gate with no structured output | **Fixed.** Each scenario runs under `catch_unwind`; a panic becomes a `scenario_failed` violation with the panic message and context. Ledger `evolve` made total (saturating). **Not fixed:** `Spec::scenarios()` called from `describe` still panics loudly (no scenario result to attach it to); tracked for M1a. |
| 2 | HIGH | Run-time gate checks have almost no negative tests | **Fixed.** `crates/triad-core/tests/harness.rs`: 22 negative tests (undeclared/unlisted errors and events, duplicate codes, wrong error code, determinism, round-trips, contradictory/missing expectations, invariants in `given`/after events, step prefix, `UNNAMED_HINT`, never-exercised errors, panics, declaration problems). |
| 3 | MED | Strict coverage is per aggregate, not per command | **Fixed.** Observations are `(command, code)`/`(command, event)`; new warnings `command_error_never_exercised`, `command_emit_never_observed`. |
| 4 | MED | `uncovered_commands` ignores variants missing from `declaration()` | **Fixed.** Coverage has `undeclared_variants`, read from the command schema. |
| 5 | MED | Unregistered aggregate / empty app passes | **Partly fixed.** New `no_aggregates`, `aggregate_without_scenarios`. **Rejected:** `assert_spec_passes::<A>()` — the real fix is the M1a derive/inventory; a second API now would have to be kept compatible. |
| 6 | MED | Error-enum completeness not checked | **Partly fixed.** Warning `error_declaration_mismatch` when the schema variant count differs from the declared codes. **Rejected for M0:** a required `DomainError::codes()` (would burden every user; the derive will generate it). DESIGN §7.2 reworded. |
| 7 | MED | A `then_state`-only step counts as coverage | **Fixed.** A step needs an outcome expectation. |
| 8 | MED | Determinism check overclaimed | **Fixed in the doc** (it is a smoke check). Not strengthened: a real fix needs a lint or the simulator. |
| 9 | MED | Internally tagged unit variant named after its tag | **Fixed.** Names are validated against schema variants; `UNNAMED_HINT` reached and asserted. Tag-like `const`/`enum` properties are rejected in `schema_variant_names`. |
| 10 | MED | Duplicate declarations undetected | **Fixed.** `duplicate_declaration`. |
| 11 | MED | Stub contradicts AGENTS.md and does not compile for most variants | **Fixed.** Stub uses `Self::scenario(`, picks unit/tuple/struct syntax from the schema, and `todo_scenario_name` warns on `TODO…` names. |
| 12 | MED | CLI paths not strict | **Fixed.** Unknown aggregate/command errors name valid values; repeated value flags and extra `help` args rejected. Tests added. |
| 13 | MED | `Aggregate::Id` bounds incomplete | **Fixed.** `Clone + Debug + Eq + Hash + Display + FromStr<Err: Display> + Send + Sync + 'static`. |
| 14 | MED | §4.7 rules not enforced (names, `triad.*`) | **Fixed.** `invalid_name`, `reserved_error_code`. |
| 15 | MED | DESIGN points at nonexistent `docs/spike` | **Fixed.** Paths, test count (58), lockfile numbers updated. |
| 16 | MED | Acceptance tests weaker than §12.2 | **Fixed.** AC3 asserts the stub, AC6 asserts the full context fields, AC7 denylist includes `triad-cli`, AC8 tested on the real `bank-triad`/`ledger-triad` binaries (exit 0/2), failing app exits 1 with snake_case kinds. |
| 17 | MED | `check.sh` false greens | **Fixed.** Domain crates derived from `cargo metadata`; `cargo tree` failure fails the script; wider denylist. |
| 18 | MED | Ledger is a weak second example | **Fixed.** Total `evolve`, `then_state_eq`, committed snapshot, binary tests. |
| 19 | LOW | `model_hash` depends on `preserve_order` | **Fixed.** Canonical (sorted) serialisation before hashing. |
| 20 | LOW | MSRV can drift | **Fixed.** `resolver = "3"`, CI `msrv` job on 1.85.0 with `--locked` (workflow has never run; verified locally with cargo 1.85.1). |
| 21 | LOW | §5.1 overstates serde defaults | **Fixed.** Defaults added; doc reworded; version validation deferred to M1a. |
| 22 | LOW | `check --json` lists all scenarios | **Fixed.** Failures only; `--all-results` for everything. |
| 23 | LOW | Step context resets; `given` after `when` | **Fixed.** Context carries forward; build errors for `given` after `when` and empty names. |
| 24 | LOW | `ScenarioFailed` names first step's command | **Fixed.** |
| 25 | LOW | Text output uses Debug names | **Fixed.** snake_case. |
| 26 | LOW | State partly evolved after invariant break | **Fixed.** The scenario stops after a failed step. |
| 27 | LOW | Schema heuristics edge cases (zero-variant, untagged) | **Rejected / documented.** Rare; the AGENTS.md rule forbids `untagged`/`flatten`; zero-variant commands are meaningless. |
| 28 | LOW | Missing location fields; masked serialization failures | **Fixed.** |
| 29 | LOW | `emits`/`errors` replace instead of extend | **Fixed.** Extend; accept any `IntoIterator`. |
| 30 | LOW | `Scenario` not `Send` | **Fixed.** `Send + Sync` closures. |
| 31 | LOW | Stale §9 numbers | **Fixed.** |

Fixes in commits: d21c28e, fc1b795, af01c99, 5c00dc2, 4c6e4e3 and the follow-ups on `m0-prototype`.
Note: commit 967933d fixed a lint failure I had pushed in an earlier commit; the later fixes found three more clippy
errors that had accumulated unseen (a chained `&&` had masked a failure). `scripts/check.sh` is now the only gate used before commits.

## Round 2 — 26 issues (2 high, 12 medium, 12 low); 2 of round 1's "Fixed" claims were false or incomplete

The reviewer found that round 1's fix for #1 did not cover `check`, that the `.at()` carry-forward was
only half fixed (#23), that the stub avoided its own TODO warning (#11), that the MSRV CI job probably ran
stable (#20), and that the `describe --aggregate` error did not list valid names (#12). All of those are corrected below.

| # | Sev | Issue | Outcome |
|---|-----|-------|---------|
| 1 | HIGH | Panic in `Spec::scenarios()`/`declaration()` still crashed `check` and `assert_passes` (the catalog was built outside `catch_unwind`) | **Fixed.** Model building catches panics (`AggregateModel::build_error`); `check` reports `spec_panicked`; tests for both a panicking `scenarios()` and `declaration()`. Round 1's log entry was wrong and is superseded by this row. |
| 2 | HIGH | `.at()`/`.as_actor()` after a step's `then_*` silently rewrote the previous step | **Fixed.** They set the context of the *next* `when` (and later steps inherit it); calling them after the last step is a failure. Tests assert step clocks `[0, 1000, 1000]` and `[500, 900]`. The bank example had relied on the old behaviour and was updated. |
| 3 | MED | State/command round trip can't see `#[serde(skip)]` loss | **Fixed.** The `Debug` form of original and deserialized value is compared as well; tests for both state and command. |
| 4 | MED | Stub avoids `todo_scenario_name` | **Fixed.** Stub is named `TODO <Command>: …`; the check is case-insensitive and now an **error**. |
| 5 | MED | `assert_passes` is lenient | **Fixed.** `assert_passes` is strict; `assert_passes_with(app, CheckOptions::lenient())` opts out. |
| 6 | MED | `harness.rs` doesn't test what its header says | **Mostly fixed.** New `harness_more.rs` covers state/command round trips, initial-state invariant, expectation/outcome mismatches, undeclared command and event, `command_emit_never_observed`. Header reworded. **Still untested:** `UNNAMED_HINT` for events, `unsupported_representation` for an event enum; no "every kind has a test" meta-test yet. |
| 7 | MED | Flaky shared `AtomicU32` | **Fixed.** `thread_local!`. |
| 8 | MED | Violations lack structured subject fields (`event`, `code`, `source`) | **Deferred to M1a** (changes the published JSON shape; best done once together with `Deserialize` for the report). |
| 9 | MED | `query uncovered_commands` mixes keys and prose | **Deferred to M1a** (same reason: output shape change). |
| 10 | MED | Purity only enforced via dependency names | **Deferred to M1a** (clippy `disallowed-methods` + `check --lints`). DESIGN §7.1 no longer calls the grep an existing defence. |
| 11 | MED | MSRV job may build with stable | **Fixed.** `RUSTUP_TOOLCHAIN=1.85.0` for the job and a `rustc --version` step. Still unverified on GitHub (the workflow has never run). |
| 12 | MED | §7.2 table incomplete | **Fixed.** All kinds listed. Grep-the-doc test deferred. |
| 13 | MED | Bank `decide` can overflow | **Fixed.** Saturating arithmetic; regression test with `overdraft_limit_cents: u64::MAX`. |
| 14 | MED | Default `next` hint doesn't work | **Fixed.** Default is `cargo run -q -p <app>-triad --`; asserted in a test. |
| 15 | LOW | `describe --aggregate Nope` doesn't list names | **Fixed.** Test asserts the names. |
| 16 | LOW | `--all-results` without `--json` ignored; `--aggregate=X` | **Half fixed.** `--all-results` alone is now an error. `--aggregate=X` still gives "unknown flag" without a hint (deferred). |
| 17 | LOW | `non_exhaustive`, `Deserialize` for reports | **Half fixed.** `ViolationKind` and `CheckOptions` are `#[non_exhaustive]` (`CheckOptions::strict()/lenient()`); `Deserialize` for `CheckReport` deferred to M1c. |
| 18 | LOW | `TRIAD_UPDATE` leak in CI | **Fixed.** Snapshot tests refuse to write when `CI` is set; `check.sh` unsets it. |
| 19 | LOW | DESIGN drift | **Partly fixed:** `next` hint, §5.4 flags, §11 denylist text, runner docs, `Scenario::new` rustdoc. **Left:** §5.1 sample hash/coverage, §9.1 excerpt (old `Id` bounds, stale `impl Ctx`), §4.7 `rename_all` wording, §14 size. Section 9 now says its excerpts are from the first spike. |
| 20 | LOW | Invariant ids not validated | **Deferred.** |
| 21 | LOW | `ErrorDecl::http` / `EventDecl::version` unchecked | **Deferred.** |
| 22 | LOW | Error completeness check silently skipped for non-enum errors | **Deferred.** |
| 23 | LOW | `#[allow(too_many_arguments)]` | **Fixed.** `#[expect(..., reason)]`. |
| 24 | LOW | TODO check case-sensitive | **Fixed.** |
| 25 | LOW | Panic hook noise on stderr | **Deferred** (needs a global panic-hook swap; do it in the M1a reporter). |
| 26 | LOW | AC3/AC4 tested on toy aggregates | **Rejected as stated** (a filtered `Spec` wrapper over the bank adds machinery for no new coverage); the criteria's text in §12.2 should say "an aggregate like `Account`". Not yet reworded. |

## Round 3 — 21 issues (1 high, 11 medium, 9 low); one of round 2's "Fixed" claims was incomplete

The reviewer confirmed most of the round-2 fixes, and found that R2#1 still left `invariants()`, `state_schema()` and `JsonSchema` impls outside `catch_unwind`. Three round-2 fixes created new problems (Debug compare vs `HashMap`, TODO names matching any "todo" prefix, `.at()` between `when` and `then`).

| # | Sev | Issue | Outcome |
|---|-----|-------|---------|
| H1 | HIGH | Panic in `invariants()`, `state_schema()` or a `JsonSchema` impl still crashed `check`/`describe`/`assert_passes` | **Fixed.** The whole of `model()` (including schemas and invariants) runs under `catch_unwind` and is reported as `spec_panicked`. Tests for a panicking `invariants()` and `state_schema()`. The R2#1 log row overstated the fix and is superseded by this one. |
| M1 | MED | `Debug` round-trip compare flaps on `HashMap`/`HashSet` | **Fixed.** State and command now require `PartialEq`; the check compares typed values (order-independent for maps) instead of `Debug`. 64-iteration regression test with a 3-entry `HashMap`. |
| M2 | MED | `todo_scenario_name` matched any name starting with "todo" | **Fixed.** Only `TODO`, `TODO …`, or `TODO:…`. "Todo item is created" is not flagged. Still an error, and a test asserts `passed == false`. |
| M3 | MED | `.at()`/`.as_actor()` between `when` and `then_*` silently applied to the next step | **Fixed.** That placement is a build error; the carry-forward test uses the canonical "before `when`" placement and asserts every step's context. AGENTS.md rule 8 notes the rule. |
| M4 | MED | DESIGN §7.1 still taught the old `.when().as_actor().then()` pattern | **Fixed.** Excerpt matches `account.rs` and documents the placement rule. |
| M5 | MED | `#[schemars(skip)]` / `#[serde(skip)]` variants slip past the gate | **Documented** (AGENTS.md rule 4, DESIGN §4.7 and §9.3) as an M0 hole the M1a derive closes. Not closed in M0: names still come from the schema. |
| M6 | MED | Committed `triad.model.json` had no schemas, so M1c `triad diff` couldn't see shape changes | **Fixed.** Snapshots are still location-free but **include schemas** (bank ≈ 22 KB). T12 and §4.6 updated. `--no-schemas` remains a CLI flag for a smaller agent context. |
| M7 | MED | Registration errors were not visible in `describe` | **Fixed.** `Catalog.registration_errors` (omitted when empty); text `describe` prints them; test on a duplicate registration. |
| M8 | MED | R2#4/#5 untested | **Fixed.** TODO-name test asserts `Severity::Error` and `passed == false`; `assert_passes` panics on the warnings-only `Warny` app (`assert_passes_with(..., lenient())` does not). |
| M9 | MED | `harness_more` accepted the wrong violation kind | **Fixed.** Asserts `CommandNotDeclared` with the `Undeclared` name, stub, and `command` field, and no `UnsupportedRepresentation`. |
| M10 | MED | Some command-scoped violations left `command` empty | **Fixed.** `command_not_declared`, command-side `declared_without_variant`, `invalid_name`, and `duplicate_declaration` fill `command`. (New `event`/`code`/`source` fields remain deferred to M1a — R2#8.) |
| M11 | MED | `command_not_declared` / `event_not_declared` had no stub | **Fixed.** Stubs are `.command(CommandDecl::new("…")…)` and `.event(EventDecl::new("…"))`. |
| L1 | LOW | Comment claimed the clock never goes back | **Fixed** the comment only. A monotonic-clock build error is deferred. |
| L2 | LOW | No `.as_anonymous()` | **Deferred** (M1a API). |
| L3 | LOW | Uncompilable stub for a declared-without-variant command | **Deferred.** |
| L4 | LOW | `UNNAMED_HINT` repeated per event | **Deferred.** |
| L5 | LOW | Text `describe` hid `build_error` | **Fixed.** Printed when set. |
| L6 | LOW | Thread-local test isolation | **Partly:** new panic-flag tests use a drop guard. Broader reset-on-drop is deferred. |
| L7 | LOW | Smaller doc drift | **Partly fixed** (ledger is listed under M0 in §11). §7.3/`t-triad`, §9.3 wording leftovers deferred. |
| L8 | LOW | `generator` churns snapshots on a version bump | **Deferred.** |
| L9 | LOW | Snapshot test gave no diff | **Fixed.** `assert_eq!` on the JSON. |

The promised R2#26 reword of AC3/AC4 ("an aggregate like `Account`") is still not done (low, cosmetic).
