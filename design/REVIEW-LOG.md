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

## Docs / examples review — Round 1 (branch `docs-examples`)

Reviewer: Claude Code (Opus), read-only, against the `docs-examples` branch. Full text:
`/workspace/triad-rust-design/review-docs-round1.md`. "Fixed" means a commit on
`docs-examples`. The reviewer could not run `cargo`/`docker`/`terraform`; every finding
came from reading the files. Item numbers are the reviewer's (`F1`–`F19`).

### Incident (logged as requested by F8)

During Ministack verification, AWS CLI v1 ignored `AWS_ENDPOINT_URL` for SQS. Two
`create-queue` calls with the dummy key `test` were sent to `queue.amazonaws.com` and
rejected. **No real credentials were on the box**, and AWS rejected the requests. The
`awsl()` wrapper (explicit `--endpoint-url`) was added, and F8 later forces dummy keys,
unsets `AWS_PROFILE` / `AWS_DEFAULT_PROFILE` / `AWS_SESSION_TOKEN` / `AWS_SECURITY_TOKEN`,
and refuses a non-local `AWS_ENDPOINT_URL` unless `TRIAD_ALLOW_NONLOCAL_ENDPOINT=1`.

| # | Sev | Issue | Outcome |
|---|-----|-------|---------|
| F1 | HIGH | Every outbox row from one command shared the post-change version; SQS body omitted the outbox id; docs told consumers to dedupe on `(aggregate, stream_id, version)`, so a multi-event command would drop events after the first | **Fixed.** Event-sourced writes stamp each row with its own stream version; state-stored writes still share the row version (documented). The SQS body includes `outbox_id`. Consumers are told to dedupe on `outbox_id`. Tests: memory (`outbox.rs`) and Postgres (`multi_event_appends_get_one_outbox_version_per_event`). |
| F2 | MED | `status.md` / README listed Docker and AWS under "Works today" even though they had never been run | **Fixed.** Third label **Written, not yet run**. Docker and AWS moved there in `status.md`, the README tables, `docs/README.md` and `docs/infra.md`. |
| F3 | MED | `PostgresStore` was listed as covered by CI, but CI had no Postgres and skipped the tests | **Fixed.** The `check` job now has a `postgres:17` service and sets `TRIAD_TEST_DATABASE_URL`. Status and README say **verified manually** until that job has run on GitHub (the workflow is `workflow_dispatch` / `pull_request` only; it has not been triggered). |
| F4 | MED | `COPY . .` brought `rust-toolchain.toml` (`channel = "stable"`) into the pinned `rust:1.100-alpine3.22` image | **Fixed.** `rust-toolchain.toml` is in `.dockerignore`. The `1.100-alpine3.22` tag exists on Docker Hub (checked 2026-12-03). The image itself has still not been built. |
| F5 | MED | Domain-error fields were only in `detail` text, so the hint's `available_cents` was not a field | **Fixed.** `Problem` has an `error` extension member (serialized domain error) and a `Problem::new` constructor. Quickstart and tutorial bodies were re-run and updated. |
| F6 | MED | The app connects as the RDS master user | **Documented** under AWS known limitations. A least-privilege app role is not built (deferred). |
| F7 | MED | `/readyz` pings a pooled connection, so it misses a rotated RDS password | **Documented** (runbook: force a new ECS deployment after rotation). App-side refresh is not built (deferred). |
| F8 | MED | `env.sh` kept real credentials / profiles already in the shell | **Fixed.** Forces `test`/`test`, unsets profile and session-token vars, refuses non-local endpoints unless `TRIAD_ALLOW_NONLOCAL_ENDPOINT=1`. See the incident above. |
| F9 | MED | `pending_outbox` took no lock, so several replicas would publish the same rows | **Fixed.** Migration `20261203000002` adds `claimed_until`. Postgres claims with `FOR UPDATE SKIP LOCKED` for a 30-second lease. Concurrent-claim test added. `MemoryStore` is single-process and does not lease. |
| F10 | LOW | 500/503 `detail` leaked sqlx / S3 error text to clients | **Fixed.** Store, Corrupt, Unregistered and export/S3 failures get a generic detail; the full error is logged with `tracing`. |
| F11 | LOW | `export` hard-coded event-sourced `load_events` and would 404 if Account became state-stored | **Fixed.** Export checks the catalog persistence and returns `501 triad.not_configured` otherwise. |
| F12 | LOW | A state-stored command with no events still saved a row and bumped the version | **Fixed.** `save_state` is skipped when there are no events, matching the event-sourced path. Test `no_events_writes_nothing_for_either_persistence`. |
| F13 | LOW | RDS CA bundle `ADD` had no checksum; `.dockerignore` let Terraform state into the build context | **Fixed.** `ADD --checksum=sha256:90a6f1a7978a1b1b096dca6c57511ca48d3b8cf052f8e704baf358f34ea2f21b` (hash taken 2026-12-03). Terraform state, `.terraform/` and `*.tfvars` (except `*.tfvars.example`) are ignored. |
| F14 | LOW | Only `docs/cli.md` console blocks were re-run; exit codes were ignored | **Fixed.** `scripts/check_docs.py` also checks `docs/quickstart.md` and `docs/tutorial.md`, and records a non-zero status as a final `[exit N]` line. Deterministic `describe`/`check` blocks in the quickstart and tutorial were converted to `console` blocks. |
| F15 | LOW | Tutorial step 9 omitted the full manifest and `use` lines | **Fixed.** Step 9 now shows the committed `Cargo.toml` and `main.rs` in full. |
| F16 | LOW | Push hard-coded `:v1` vs `var.image_tag`; teardown left object versions and failed on an empty ECR repo | **Fixed.** Push uses `$TAG` that must equal `image_tag`. New `allow_destroy_with_data` sets S3 `force_destroy` and ECR `force_delete`. Teardown deletes object versions and skips `batch-delete-image` when the repo is empty. |
| F17 | LOW | A failing `compose config` could leave `.env.check` behind | **Fixed.** `trap 'rm -f .env.check' EXIT` inside the subshell. |
| F18 | LOW | `user_invocable: true` is not a Claude Code frontmatter key | **Fixed.** The line was dropped (default is invocable). |
| F19 | MED | Missing CI smoke, no tflocal plan, no tasks-server Docker, no LICENSE, skills.md private-repo note | **Partly fixed.** A `smoke` CI job runs `smoke.sh` against Ministack + Postgres services (dummy credentials only). The private-repo note was already in `docs/skills.md` (**rejected** as missing). **Deferred:** `tflocal` / `terraform plan` against Ministack; a Docker path for `tasks-server`; LICENSE files (copyright holder not decided). The new CI jobs have not been run on GitHub. |


## Docs / examples review — Round 2 (branch `docs-examples`)

Reviewer: Claude Code (Opus), read-only, against head `d34fb3b`. Full text:
`/workspace/triad-rust-design/review-docs-round2.md`. The reviewer confirmed 15 of 19
round-1 fixes in the files, and found leftover accuracy/test issues around the new
dedupe key and the outbox lease.

| # | Sev | Issue | Outcome |
|---|-----|-------|---------|
| N1 | MED | `outbox_id` is only unique per database or per `MemoryStore` process; docs treated it as a global dedupe key (same data-loss class as F1, different key) | **Documented.** Scope is spelled out in `infra.md`, `concepts.md`, `bank-server/README.md` and the infra skill. For event-sourced aggregates, `(aggregate, stream_id, version)` is recommended across restarts. A globally unique event id remains **deferred** to M1b (the planned envelope). |
| N2 | MED | The documented SQS message body omitted `outbox_id` | **Fixed.** Example body includes `"outbox_id":2`. |
| N3 | MED | "Works today" was defined as "covered by `scripts/check.sh`", which contradicted "verified manually" rows; four pages still described two labels | **Fixed.** The definition now allows manual verification, stated per row. `status.md`, `docs/README.md`, `concepts.md` and `testing.md` describe three labels. |
| N4 | MED | After the lease change, the "can be marked" test could no longer fail (a claimed unmarked row is also hidden), and lease expiry was untested | **Fixed.** The test now checks `published_at` via `outbox_is_published`, then expires claims and re-queries. New test `an_unmarked_row_is_claimable_again_after_the_lease_expires`. Both ran against PostgreSQL 17 (8 tests passed). |
| N5 | LOW | "Two relays never send the same row at the same time" overclaimed; no note on SQS ordering | **Fixed** in `infra.md` and the skill: a batch can outlast the 30 s lease; consumers should order event-sourced messages by `version`. Releasing a claim on error is deferred. |
| N6 | LOW | Teardown used invalid JMESPath `(Versions+DeleteMarkers)` | **Fixed.** The manual version-delete was removed; teardown relies on `allow_destroy_with_data` (`force_destroy` / `force_delete`), which was already required. |
| N7 | LOW | `testing.md` still said "all five tests passed" | **Fixed.** List and count updated to eight, after a real run on 2026-12-03. |
| N8 | LOW | Ministack README smoke output missed the new `e.g. <body>` line | **Fixed.** Pasted from the last successful smoke run (includes `outbox_id`). |
| N9 | LOW | Outbox tests claim table-wide and could stall a running app's relay, or miss rows on a reused DB with >10,000 unpublished | **Partly fixed.** `testing.md` now requires a dedicated test database. Tests mark their own rows published afterwards. A throwaway schema per run is deferred. |
| N10 | LOW | `UndeclaredBehaviour` and `InvariantViolated` 500s were not logged | **Fixed.** `exec_problem` logs them; the detail (useful invariant/event names) is unchanged. |
| N11 | LOW | `AWS_ENDPOINT_URL_SQS` / `_S3` and `AWS_IGNORE_CONFIGURED_ENDPOINT_URLS` could still bypass `env.sh` | **Fixed.** Those variables are unset alongside the profile/token vars. Credentials remain forced to `test`. |

Round-1 follow-ups the reviewer marked incomplete (F2 leftovers, F3 `testing.md` count, F9/F16 side effects) are covered by N2–N7 above. No new finding described unbuilt features as working or put real AWS at risk.


## Install-first / `cargo-triad` / discovery / migration review — Round 1 (branch `docs-examples`)

Reviewer: Claude Code (Opus), read-only, against head `a366309`. Full text:
`/workspace/triad-rust-design/review-install-round1.md`. The reviewer confirmed that the release
workflow only dry-runs, the trusted-publishing description is right, packaging includes every
template, MSRV 1.85 holds, the `Store` / `aggregate_routes` / `EventDecl::version` claims match the
code, and the cited DDD sources are accurate. No finding described unbuilt tooling as working.

| # | Sev | Issue | Outcome |
|---|-----|-------|---------|
| I1 | HIGH | `cargo triad new --version V` wrote `triad-core = "V"`; those names on crates.io belong to an unrelated project (dependency confusion). Docs said `--version` "cannot work" and `cargo add triad-core` "does not work yet" (both succeed, with the wrong crate) | **Fixed.** `--version` is a hard error with the reason. `status.md`, `quickstart.md`, `publishing.md`, `cli.md` and the `triad-cli` skill say never to `cargo add triad-core`. `publishing.md` blocker 1 lists the places `cargo-triad` hard-codes the names. A test covers it |
| I2 | HIGH | Migration skill let an agent scaffold and write notes inside the legacy repo, breaking "never modify the legacy system" | **Fixed.** New step 0: a directory outside the legacy tree and outside any Cargo workspace; `cargo triad new` runs there first; INVENTORY/PLAN live in the new project; refuse to scaffold inside the legacy checkout. Same in `migrate.md` and `migration.md` step 4 |
| I3 | HIGH | "Shadow every request" would send writes to the live new service: duplicate outbox side effects, a dual write | **Fixed.** Shadow reads and safe requests only; replay writes against an isolated copy with the relay off; "the new service publishes nothing before cut-over" added to the checklist, the skill and the command |
| I4 | MED | `cargo triad new` under a Cargo workspace succeeded but the project could not build, with a cut-off error | **Fixed.** `new` refuses inside a workspace (test added). `cargo metadata` failures now show Cargo's full message |
| I5 | MED | Name checks missed `triad_core`, `triad_cli`, `serde_json` and Rust keywords | **Fixed.** Reserved names are compared in identifier form, with a keyword list; unit and e2e tests |
| I6 | MED | Every failed `cargo build` (fetch or auth failure, missing bin) was exit 101, "did not compile" | **Fixed.** 101 only when rustc reported an error (diagnostics are now rendered from `--message-format=json`); other failures exit 2 with a setup message. Test added (unreachable git source) |
| I7 | MED | Skills' install command lacked `--branch docs-examples` while `main` has no `cargo-triad`; skills told agents to run `gh auth setup-git`, which edits the global `~/.gitconfig` | **Fixed.** Skills, commands and `AGENTS.md` say to add the branch until the merge, to ask before `gh auth setup-git`, or to use `CARGO_NET_GIT_FETCH_WITH_CLI=true` for one command |
| I8 | MED | The opening-event backfill ("a scenario like any other event") does not satisfy the strict gate (a `given` does not count) and an `Import` command is reachable over unauthenticated HTTP | **Fixed in the docs.** `migration.md` and the skill explain the gate rule, the exposure, the `ctx.actor` guard behind an authenticating proxy, and the `Store::append_events` alternative. No code change |
| I9 | MED | "Cannot rot" overclaimed: the e2e replays compared only substrings, and the `text` blocks are not checked by `check_docs.py` | **Fixed.** The replay tests now assert that `docs/quickstart.md` and `docs/discovery.md` contain the real output (full text for the quickstart and stage-1/final blocks; every non-`...` line for the discovery stub block) |
| I10 | MED | The discovery skill wrote `docs/domain/` before scaffolding, outside the project | **Fixed.** Scaffold first (step 1), notes under `<name>/docs/domain/`; `discover.md` and `discovery.md` updated |
| I11 | LOW | `cli.md` exit-code table lacked 101 and the setup-error cases | **Fixed** |
| I12 | LOW | Source options silently overridden (`TRIAD_RS_PATH`, `--version` with pins, several pins); unescaped TOML | **Fixed.** Explicit flags beat the env var; conflicts are errors; values are TOML-escaped; control characters rejected |
| I13 | LOW | Tutorial claimed Steps 2 to 8 work standalone; only the finished `lib.rs` plus `check --strict` was checked | **Fixed.** Now Steps 2 to 7, with Step 8 labelled as written for the clone |
| I14 | LOW | Generated projects in e2e tests had no lockfile, so a new upstream release could break CI; temp dirs left behind | **Fixed.** The workspace `Cargo.lock` is copied in; temp dirs are removed |
| I15 | LOW | `check_docs.py` assumed `./target` or `$CARGO_TARGET_DIR` for the binary | **Fixed.** It reads the executable path from Cargo's JSON output |
