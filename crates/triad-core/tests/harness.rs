//! Negative tests for the run-time half of the gate: most failure strings and violation kinds the
//! harness can produce are provoked here (the rest in `harness_more.rs` and `gate.rs`; the
//! `UNNAMED_HINT` for *events* and `unsupported_representation` for an event enum are still
//! untested) with a `Probe` aggregate whose behaviour is selected per
//! test (thread-locals, so parallel tests do not interfere).

use std::cell::{Cell, RefCell};

use triad_core::prelude::*;
use triad_core::{CheckOptions, CheckReport, ViolationKind, check};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
struct Probe {
    n: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
enum Cmd {
    Ok,
    Reject,
    RejectUndeclared,
    Wander,
    Flip,
    Boom,
    Lossy,
    Grow,
    Noop,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
enum Evt {
    Done,
    Hidden,
    Smudged {
        #[serde(skip)]
        x: u32,
    },
    Grew,
}

#[derive(Debug, PartialEq, Eq, Serialize, JsonSchema)]
enum PErr {
    Declared,
    Other,
}
impl std::fmt::Display for PErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for PErr {}
impl DomainError for PErr {
    fn code(&self) -> &'static str {
        match self {
            Self::Declared => "probe.declared",
            Self::Other => "probe.other",
        }
    }
}

thread_local! {
    static FLIP: Cell<u32> = const { Cell::new(0) };
    static SCENARIOS: RefCell<fn() -> Vec<Scenario<Probe>>> = const { RefCell::new(Vec::new) };
    static DECL: RefCell<fn(Declaration) -> Declaration> = const { RefCell::new(|d| d) };
    static PANIC_INVARIANTS: Cell<bool> = const { Cell::new(false) };
    static PANIC_STATE_SCHEMA: Cell<bool> = const { Cell::new(false) };
}

struct FlagGuard(&'static std::thread::LocalKey<Cell<bool>>);
impl FlagGuard {
    fn set(flag: &'static std::thread::LocalKey<Cell<bool>>) -> Self {
        flag.with(|c| c.set(true));
        Self(flag)
    }
}
impl Drop for FlagGuard {
    fn drop(&mut self) {
        self.0.with(|c| c.set(false));
    }
}

impl Aggregate for Probe {
    const NAME: &'static str = "Probe";
    type Id = String;
    type Command = Cmd;
    type Event = Evt;
    type Error = PErr;

    fn initial() -> Self {
        Self::default()
    }

    fn decide(&self, command: &Cmd, _ctx: &Ctx) -> Result<Vec<Evt>, PErr> {
        match command {
            Cmd::Ok => Ok(vec![Evt::Done]),
            Cmd::Reject => Err(PErr::Declared),
            Cmd::RejectUndeclared => Err(PErr::Other),
            Cmd::Wander => Ok(vec![Evt::Hidden]),
            Cmd::Flip => {
                let calls = FLIP.with(|f| {
                    f.set(f.get() + 1);
                    f.get()
                });
                if calls % 2 == 1 {
                    Ok(vec![Evt::Done])
                } else {
                    Ok(vec![])
                }
            }
            Cmd::Boom => panic!("boom in decide"),
            Cmd::Lossy => Ok(vec![Evt::Smudged { x: 5 }]),
            Cmd::Grow => Ok(vec![Evt::Grew; 11]),
            Cmd::Noop => Ok(vec![]),
        }
    }

    fn evolve(&mut self, event: &Evt) {
        if matches!(event, Evt::Grew) {
            self.n += 1;
        }
    }

    fn declaration() -> Declaration {
        let base = Declaration::new()
            .command(CommandDecl::new("Ok").emits(["Done"]))
            .command(CommandDecl::new("Reject").errors(["probe.declared"]))
            .command(CommandDecl::new("RejectUndeclared"))
            .command(CommandDecl::new("Wander").emits(["Done"]))
            .command(CommandDecl::new("Flip").emits(["Done"]))
            .command(CommandDecl::new("Boom"))
            .command(CommandDecl::new("Lossy").emits(["Smudged"]))
            .command(CommandDecl::new("Grow").emits(["Grew"]))
            .command(CommandDecl::new("Noop"))
            .event(EventDecl::new("Done"))
            .event(EventDecl::new("Hidden"))
            .event(EventDecl::new("Smudged"))
            .event(EventDecl::new("Grew"))
            .error(ErrorDecl::new("probe.declared"));
        DECL.with(|hook| (hook.borrow())(base))
    }

    fn invariants() -> Vec<Invariant<Self>> {
        if PANIC_INVARIANTS.with(Cell::get) {
            panic!("invariants exploded");
        }
        vec![Invariant::new("n_within_max", "n never exceeds 10.", |s| {
            s.n <= 10
        })]
    }

    fn state_schema() -> Option<serde_json::Value> {
        if PANIC_STATE_SCHEMA.with(Cell::get) {
            panic!("state_schema exploded");
        }
        None
    }
}

impl Spec for Probe {
    fn scenarios() -> Vec<Scenario<Self>> {
        SCENARIOS.with(|s| (s.borrow())())
    }
}

fn run(scenarios: fn() -> Vec<Scenario<Probe>>) -> CheckReport {
    run_with(scenarios, |d| d)
}

fn run_with(
    scenarios: fn() -> Vec<Scenario<Probe>>,
    decl: fn(Declaration) -> Declaration,
) -> CheckReport {
    SCENARIOS.with(|s| *s.borrow_mut() = scenarios);
    DECL.with(|d| *d.borrow_mut() = decl);
    let app = App::new("probe").aggregate::<Probe>(Persistence::EventSourced);
    check(&app, CheckOptions::default())
}

fn failures(report: &CheckReport) -> String {
    report
        .results
        .iter()
        .flat_map(|r| r.failures.iter().cloned())
        .collect::<Vec<_>>()
        .join(" | ")
}

fn has_kind(report: &CheckReport, kind: ViolationKind) -> bool {
    report.violations.iter().any(|v| v.kind == kind)
}

/// Covers every command so only the scenario under test can fail.
fn cover_rest() -> Vec<Scenario<Probe>> {
    vec![
        Probe::scenario("ok").when(Cmd::Ok).then_events([Evt::Done]),
        Probe::scenario("reject")
            .when(Cmd::Reject)
            .then_error("probe.declared"),
        Probe::scenario("undeclared error")
            .when(Cmd::RejectUndeclared)
            .then_error("probe.other"),
        Probe::scenario("wander")
            .when(Cmd::Wander)
            .then_events([Evt::Hidden]),
        Probe::scenario("flip").when(Cmd::Flip).then_no_events(),
        Probe::scenario("boom").when(Cmd::Boom).then_no_events(),
        Probe::scenario("lossy")
            .when(Cmd::Lossy)
            .then_events([Evt::Smudged { x: 5 }]),
        Probe::scenario("grow").when(Cmd::Grow).then_no_events(),
        Probe::scenario("noop").when(Cmd::Noop).then_no_events(),
    ]
}

#[test]
fn wrong_expected_error_code_is_reported() {
    let report = run(|| {
        vec![
            Probe::scenario("x")
                .when(Cmd::Reject)
                .then_error("probe.other"),
        ]
    });
    assert!(failures(&report).contains("expected error `probe.other`, got `probe.declared`"));
}

#[test]
fn undeclared_error_and_unlisted_error_are_reported() {
    let report = run(|| {
        vec![
            Probe::scenario("x")
                .when(Cmd::RejectUndeclared)
                .then_error("probe.other"),
        ]
    });
    let text = failures(&report);
    assert!(
        text.contains("error `probe.other` is not declared"),
        "{text}"
    );
    assert!(text.contains("declares errors"), "{text}");
}

#[test]
fn undeclared_emit_that_is_declared_as_event_but_not_listed_is_reported() {
    let report = run(|| {
        vec![
            Probe::scenario("x")
                .when(Cmd::Wander)
                .then_events([Evt::Hidden]),
        ]
    });
    assert!(failures(&report).contains("declares emits"));
}

#[test]
fn nondeterministic_decide_is_reported() {
    let report = run(|| vec![Probe::scenario("x").when(Cmd::Flip).then_no_events()]);
    assert!(failures(&report).contains("not deterministic"));
}

#[test]
fn a_panic_in_user_code_is_a_structured_failure_and_other_scenarios_still_run() {
    let report = run(|| {
        vec![
            Probe::scenario("boom").when(Cmd::Boom).then_no_events(),
            Probe::scenario("fine")
                .when(Cmd::Ok)
                .then_events([Evt::Done]),
        ]
    });
    assert_eq!(report.results.len(), 2);
    assert!(!report.results[0].passed && report.results[1].passed);
    let context = report.results[0].context.as_ref().unwrap();
    assert!(
        context["panic"]
            .as_str()
            .unwrap()
            .contains("boom in decide")
    );
    assert!(failures(&report).contains("user code panicked"));
}

#[test]
fn an_event_that_does_not_round_trip_is_reported() {
    let report = run(|| {
        vec![
            Probe::scenario("x")
                .when(Cmd::Lossy)
                .then_events([Evt::Smudged { x: 5 }]),
        ]
    });
    assert!(failures(&report).contains("does not round-trip"));
}

#[test]
fn a_given_event_that_does_not_round_trip_is_reported() {
    let report = run(|| {
        vec![
            Probe::scenario("x")
                .given([Evt::Smudged { x: 5 }])
                .when(Cmd::Noop)
                .then_no_events(),
        ]
    });
    assert!(failures(&report).contains("`given` event #0 does not round-trip"));
}

#[test]
fn invariant_violated_by_emitted_events_is_reported() {
    let report = run(|| vec![Probe::scenario("x").when(Cmd::Grow).then_no_events()]);
    assert!(failures(&report).contains("invariant `n_within_max` violated after emitted event"));
}

#[test]
fn invariant_violated_by_given_history_is_reported() {
    let report = run(|| {
        vec![
            Probe::scenario("x")
                .given(vec![Evt::Grew; 11])
                .when(Cmd::Noop)
                .then_no_events(),
        ]
    });
    assert!(failures(&report).contains("`given` history violates invariant `n_within_max`"));
}

#[test]
fn contradictory_expectations_are_reported() {
    let report = run(|| {
        vec![
            Probe::scenario("x")
                .when(Cmd::Reject)
                .then_error("probe.declared")
                .then_events([Evt::Done]),
        ]
    });
    assert!(failures(&report).contains("contradictory expectations"));
}

#[test]
fn a_step_without_expectations_is_reported() {
    let report = run(|| vec![Probe::scenario("x").when(Cmd::Ok)]);
    assert!(failures(&report).contains("step has no `then_*` expectation"));
}

#[test]
fn a_step_with_only_state_expectations_does_not_count() {
    let report = run(|| {
        vec![
            Probe::scenario("x")
                .when(Cmd::Ok)
                .then_state("anything", |_| true),
        ]
    });
    assert!(failures(&report).contains("only has `then_state*`"));
}

#[test]
fn builder_misuse_is_reported() {
    let report = run(|| {
        vec![
            Probe::scenario("then before when").then_events([]),
            Probe::scenario("given after when")
                .when(Cmd::Noop)
                .given([Evt::Done])
                .then_no_events(),
            Probe::scenario("no when").given([Evt::Done]),
            Probe::scenario("  ").when(Cmd::Noop).then_no_events(),
        ]
    });
    let text = failures(&report);
    assert!(
        text.contains("`then_events` was called before `when`"),
        "{text}"
    );
    assert!(text.contains("`given` was called after `when`"), "{text}");
    assert!(text.contains("scenario has no `when` command"), "{text}");
    assert!(text.contains("scenario name must not be empty"), "{text}");
}

#[test]
fn state_eq_mismatch_is_reported_and_match_passes() {
    let report = run(|| {
        vec![
            Probe::scenario("wrong")
                .when(Cmd::Ok)
                .then_events([Evt::Done])
                .then_state_eq(&Probe { n: 99 }),
            Probe::scenario("right")
                .when(Cmd::Ok)
                .then_events([Evt::Done])
                .then_state_eq(&Probe { n: 0 }),
        ]
    });
    assert!(!report.results[0].passed && report.results[1].passed);
    assert!(report.results[0].failures[0].contains("expected state"));
}

#[test]
fn multi_step_failures_are_prefixed_and_stop_the_scenario() {
    let report = run(|| {
        vec![
            Probe::scenario("x")
                .when(Cmd::Ok)
                .then_events([Evt::Done])
                .when(Cmd::Reject)
                .then_events([Evt::Done])
                .when(Cmd::Noop)
                .then_no_events(),
        ]
    });
    let result = &report.results[0];
    assert!(
        result.failures[0].starts_with("step 2: "),
        "{:?}",
        result.failures
    );
    assert_eq!(result.failed_step, Some(2));
    assert_eq!(result.commands, ["Ok", "Reject"], "step 3 must not run");
    let violation = report
        .violations
        .iter()
        .find(|v| v.kind == ViolationKind::ScenarioFailed)
        .unwrap();
    assert_eq!(violation.command.as_deref(), Some("Reject"));
}

#[test]
fn clock_and_actor_carry_forward_between_steps() {
    SCENARIOS.with(|s| {
        *s.borrow_mut() = || {
            vec![
                Probe::scenario("x")
                    .at(1_000)
                    .as_actor("alice")
                    .when(Cmd::Noop)
                    .then_no_events()
                    .when(Cmd::Noop)
                    .then_no_events(),
            ]
        }
    });
    let catalog = App::new("probe")
        .aggregate::<Probe>(Persistence::EventSourced)
        .catalog();
    let steps = &catalog.aggregates[0].scenarios[0].steps;
    for (i, step) in steps.iter().enumerate() {
        let ctx = step.ctx.as_ref().expect("ctx on every step");
        assert_eq!(ctx.now_ms, 1_000, "step {i}");
        assert_eq!(ctx.actor.as_deref(), Some("alice"), "step {i}");
    }
}

#[test]
fn declaration_problems_are_reported() {
    let report = run_with(cover_rest, |d| {
        d.error(ErrorDecl::new("probe.declared")) // duplicate code
            .error(ErrorDecl::new("triad.reserved"))
            .error(ErrorDecl::new("Bad Code"))
            .command(CommandDecl::new("Ok").emits(["Done"])) // duplicate command
            .command(CommandDecl::new("snake_case")) // invalid name (and no variant)
    });
    for kind in [
        ViolationKind::DuplicateErrorCode,
        ViolationKind::ReservedErrorCode,
        ViolationKind::DuplicateDeclaration,
        ViolationKind::InvalidName,
        ViolationKind::DeclaredWithoutVariant,
        ViolationKind::InvalidErrorCode,
    ] {
        assert!(
            has_kind(&report, kind),
            "missing {kind:?}: {:#?}",
            report.violations
        );
    }
}

#[test]
fn a_command_variant_missing_from_the_declaration_is_in_the_todo_list() {
    SCENARIOS.with(|s| *s.borrow_mut() = cover_rest);
    DECL.with(|d| {
        *d.borrow_mut() = |mut d| {
            d.commands.retain(|c| c.name != "Noop");
            d
        }
    });
    let app = App::new("probe").aggregate::<Probe>(Persistence::EventSourced);
    let todo = app.catalog().uncovered_commands();
    assert_eq!(
        todo,
        ["Probe.Noop (enum variant missing from declaration())"]
    );
}

#[test]
fn a_todo_stub_name_is_an_error_and_fails_the_gate() {
    let report = run(|| {
        vec![
            Probe::scenario("TODO: fill me in")
                .when(Cmd::Ok)
                .then_events([Evt::Done]),
        ]
    });
    let todo = report
        .violations
        .iter()
        .find(|v| v.kind == ViolationKind::TodoScenarioName)
        .expect("todo_scenario_name");
    assert_eq!(todo.severity, triad_core::Severity::Error);
    assert!(!report.passed, "an unedited stub name must fail the check");
    assert!(has_kind(&report, ViolationKind::TodoScenarioName));
    assert!(has_kind(&report, ViolationKind::ErrorNeverExercised));
    assert!(has_kind(&report, ViolationKind::EventNeverEmitted));
    assert!(has_kind(&report, ViolationKind::CommandWithoutScenario));
    let stub = report
        .violations
        .iter()
        .find(|v| v.kind == ViolationKind::CommandWithoutScenario)
        .and_then(|v| v.stub.clone())
        .unwrap();
    assert!(stub.contains("Self::scenario("), "{stub}");
    assert!(stub.contains("Cmd::"), "{stub}");
}

#[test]
fn per_command_coverage_warnings_fire_when_another_command_triggers_the_error() {
    // `probe.declared` is observed (by Reject), but the declaration also claims `Ok` can return
    // it; no scenario of `Ok` does.
    let report = run_with(cover_rest, |mut d| {
        for c in &mut d.commands {
            if c.name == "Ok" {
                c.errors.push("probe.declared");
            }
        }
        d
    });
    assert!(report.violations.iter().any(|v| {
        v.kind == ViolationKind::CommandErrorNeverExercised && v.command.as_deref() == Some("Ok")
    }));
}

#[test]
fn an_app_without_aggregates_or_scenarios_is_not_green() {
    let empty = check(&App::new("empty"), CheckOptions::default());
    assert!(!empty.passed);
    assert!(has_kind(&empty, ViolationKind::NoAggregates));

    let report = run(Vec::new);
    assert!(has_kind(&report, ViolationKind::AggregateWithoutScenarios));
    assert!(!report.passed);
}

#[test]
fn the_error_enum_variant_count_is_checked_against_declared_codes() {
    let report = run(cover_rest);
    // Probe has two error variants but only `probe.declared` is declared.
    assert!(has_kind(&report, ViolationKind::ErrorDeclarationMismatch));
}

#[test]
fn a_panic_in_scenarios_is_a_structured_violation_not_a_crash() {
    let report = run(|| panic!("scenarios exploded"));
    assert!(!report.passed);
    let violation = report
        .violations
        .iter()
        .find(|v| v.kind == ViolationKind::SpecPanicked)
        .expect("spec_panicked violation");
    assert!(violation.message.contains("scenarios exploded"));
    assert!(failures(&report).contains("user code panicked"));
}

#[test]
fn a_panic_in_declaration_is_a_structured_violation_not_a_crash() {
    let report = run_with(
        || vec![Probe::scenario("x").when(Cmd::Ok).then_events([Evt::Done])],
        |_| panic!("declaration exploded"),
    );
    assert!(!report.passed);
    assert!(has_kind(&report, ViolationKind::SpecPanicked));
}

fn step_clocks(scenario: fn() -> Vec<Scenario<Probe>>) -> Vec<i64> {
    SCENARIOS.with(|s| *s.borrow_mut() = scenario);
    let app = App::new("probe").aggregate::<Probe>(Persistence::EventSourced);
    let catalog = app.catalog();
    catalog.aggregates[0].scenarios[0]
        .steps
        .iter()
        .map(|step| step.ctx.as_ref().map_or(0, |c| c.now_ms))
        .collect()
}

#[test]
fn at_applies_to_the_next_step_and_carries_forward() {
    // `at` after a step's expectations must not rewrite that step.
    let clocks = step_clocks(|| {
        vec![
            Probe::scenario("x")
                .when(Cmd::Ok)
                .then_events([Evt::Done])
                .at(1_000)
                .when(Cmd::Ok)
                .then_events([Evt::Done])
                .when(Cmd::Ok)
                .then_events([Evt::Done]),
        ]
    });
    assert_eq!(clocks, [0, 1_000, 1_000]);
    let clocks = step_clocks(|| {
        vec![
            Probe::scenario("x")
                .at(500)
                .when(Cmd::Ok)
                .then_events([Evt::Done])
                .at(900)
                .when(Cmd::Ok)
                .then_events([Evt::Done]),
        ]
    });
    assert_eq!(clocks, [500, 900]);
}

#[test]
fn at_after_the_last_step_is_reported_because_it_has_no_effect() {
    let report = run(|| {
        vec![
            Probe::scenario("x")
                .when(Cmd::Ok)
                .then_events([Evt::Done])
                .at(5),
        ]
    });
    assert!(failures(&report).contains("after the last step"));
}

#[test]
fn a_legitimate_name_starting_with_todo_is_not_flagged() {
    let report = run(|| {
        vec![
            Probe::scenario("Todo item is created")
                .when(Cmd::Ok)
                .then_events([Evt::Done]),
        ]
    });
    assert!(!has_kind(&report, ViolationKind::TodoScenarioName));
}

#[test]
fn at_between_when_and_then_is_a_build_error() {
    let report = run(|| {
        vec![
            Probe::scenario("x")
                .when(Cmd::Ok)
                .at(1_000)
                .then_events([Evt::Done]),
        ]
    });
    assert!(failures(&report).contains("between `when` and `then_*`"));
}

#[test]
fn a_panic_in_invariants_is_a_structured_violation_not_a_crash() {
    let _g = FlagGuard::set(&PANIC_INVARIANTS);
    let report = run(|| vec![Probe::scenario("x").when(Cmd::Ok).then_events([Evt::Done])]);
    assert!(!report.passed);
    let v = report
        .violations
        .iter()
        .find(|v| v.kind == ViolationKind::SpecPanicked)
        .expect("spec_panicked");
    assert!(v.message.contains("invariants exploded"), "{}", v.message);
}

#[test]
fn a_panic_in_state_schema_is_a_structured_violation_not_a_crash() {
    let _g = FlagGuard::set(&PANIC_STATE_SCHEMA);
    let report = run(|| vec![Probe::scenario("x").when(Cmd::Ok).then_events([Evt::Done])]);
    assert!(!report.passed);
    let v = report
        .violations
        .iter()
        .find(|v| v.kind == ViolationKind::SpecPanicked)
        .expect("spec_panicked");
    assert!(v.message.contains("state_schema exploded"), "{}", v.message);
}
