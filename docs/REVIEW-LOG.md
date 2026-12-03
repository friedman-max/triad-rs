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
