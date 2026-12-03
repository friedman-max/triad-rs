//! More negative tests for the run-time gate: round-trip losses, expectation/outcome mismatches,
//! undeclared commands and events, and per-command emit coverage. Same technique as `harness.rs`
//! (a probe aggregate whose scenarios are chosen per test through thread-locals).

use std::cell::{Cell, RefCell};

use triad_core::prelude::*;
use triad_core::{CheckOptions, CheckReport, ViolationKind, check};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
struct Mini {
    n: u32,
    #[serde(skip)]
    scratch: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
enum Cmd {
    Bump,
    Keep {
        #[serde(skip)]
        x: u32,
    },
    Fail,
    Wild,
    Scratch,
    Undeclared,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
enum Evt {
    Bumped,
    Scratched,
    Rogue,
}

#[derive(Debug, PartialEq, Eq, Serialize, JsonSchema)]
enum MErr {
    Failed,
}
impl std::fmt::Display for MErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "failed")
    }
}
impl std::error::Error for MErr {}
impl DomainError for MErr {
    fn code(&self) -> &'static str {
        "mini.failed"
    }
}

thread_local! {
    static SCENARIOS: RefCell<fn() -> Vec<Scenario<Mini>>> = const { RefCell::new(Vec::new) };
    static BAD_INITIAL: Cell<bool> = const { Cell::new(false) };
}

impl Aggregate for Mini {
    const NAME: &'static str = "Mini";
    type Id = String;
    type Command = Cmd;
    type Event = Evt;
    type Error = MErr;

    fn initial() -> Self {
        Self::default()
    }

    fn decide(&self, command: &Cmd, _: &Ctx) -> Result<Vec<Evt>, MErr> {
        match command {
            Cmd::Bump => Ok(vec![Evt::Bumped]),
            Cmd::Keep { .. } | Cmd::Undeclared => Ok(vec![]),
            Cmd::Fail => Err(MErr::Failed),
            Cmd::Wild => Ok(vec![Evt::Rogue]),
            Cmd::Scratch => Ok(vec![Evt::Scratched]),
        }
    }

    fn evolve(&mut self, event: &Evt) {
        match event {
            Evt::Bumped => self.n += 1,
            Evt::Scratched => self.scratch = 1,
            Evt::Rogue => {}
        }
    }

    fn declaration() -> Declaration {
        Declaration::new()
            .command(CommandDecl::new("Bump").emits(["Bumped", "Scratched"]))
            .command(CommandDecl::new("Keep"))
            .command(CommandDecl::new("Fail").errors(["mini.failed"]))
            .command(CommandDecl::new("Wild"))
            .command(CommandDecl::new("Scratch").emits(["Scratched"]))
            .event(EventDecl::new("Bumped"))
            .event(EventDecl::new("Scratched"))
            .error(ErrorDecl::new("mini.failed"))
    }

    fn invariants() -> Vec<Invariant<Self>> {
        vec![Invariant::new(
            "never_initially",
            "Fails when armed.",
            |_| !BAD_INITIAL.with(Cell::get),
        )]
    }
}

impl Spec for Mini {
    fn scenarios() -> Vec<Scenario<Self>> {
        SCENARIOS.with(|s| (s.borrow())())
    }
}

fn run(scenarios: fn() -> Vec<Scenario<Mini>>) -> CheckReport {
    SCENARIOS.with(|s| *s.borrow_mut() = scenarios);
    let app = App::new("mini").aggregate::<Mini>(Persistence::StateStored);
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

#[test]
fn a_state_that_loses_data_in_serde_is_reported() {
    let report = run(|| {
        vec![
            Mini::scenario("x")
                .when(Cmd::Scratch)
                .then_events([Evt::Scratched]),
        ]
    });
    assert!(
        failures(&report).contains("state does not round-trip"),
        "{}",
        failures(&report)
    );
}

#[test]
fn a_command_that_loses_data_in_serde_is_reported() {
    let report = run(|| {
        vec![
            Mini::scenario("x")
                .when(Cmd::Keep { x: 5 })
                .then_no_events(),
        ]
    });
    assert!(
        failures(&report).contains("command does not round-trip"),
        "{}",
        failures(&report)
    );
}

#[test]
fn an_initial_state_that_violates_an_invariant_is_reported() {
    BAD_INITIAL.with(|b| b.set(true));
    let report = run(|| {
        vec![
            Mini::scenario("x")
                .when(Cmd::Bump)
                .then_events([Evt::Bumped]),
        ]
    });
    BAD_INITIAL.with(|b| b.set(false));
    assert!(failures(&report).contains("initial state violates invariant `never_initially`"));
}

#[test]
fn expecting_events_or_state_from_a_rejected_command_is_reported() {
    let report = run(|| {
        vec![
            Mini::scenario("events")
                .when(Cmd::Fail)
                .then_events([Evt::Bumped]),
            Mini::scenario("no events")
                .when(Cmd::Fail)
                .then_no_events()
                .then_state("anything", |_| true),
        ]
    });
    let text = failures(&report);
    assert!(text.contains("expected events [Bumped], got error `mini.failed`"));
    assert!(text.contains("expected no events, got error `mini.failed`"));
    assert!(text.contains("state expectation needs success"));
}

#[test]
fn a_command_variant_missing_from_the_declaration_is_reported() {
    let report = run(|| vec![Mini::scenario("x").when(Cmd::Undeclared).then_no_events()]);
    assert!(
        failures(&report).contains("command `Undeclared` is not declared in `Mini::declaration()`")
    );
    let undeclared = report
        .violations
        .iter()
        .find(|v| v.kind == ViolationKind::CommandNotDeclared)
        .expect("command_not_declared");
    assert!(
        undeclared.message.contains("Undeclared"),
        "{}",
        undeclared.message
    );
    assert_eq!(undeclared.command.as_deref(), Some("Undeclared"));
    assert!(
        undeclared
            .stub
            .as_deref()
            .unwrap_or("")
            .contains("CommandDecl::new(\"Undeclared\")"),
        "{:?}",
        undeclared.stub
    );
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.kind == ViolationKind::UnsupportedRepresentation)
    );
}

#[test]
fn an_emitted_event_missing_from_the_declaration_is_reported() {
    let report = run(|| {
        vec![
            Mini::scenario("x")
                .when(Cmd::Wild)
                .then_events([Evt::Rogue]),
        ]
    });
    assert!(failures(&report).contains("event `Rogue` is not declared"));
}

#[test]
fn a_declared_emit_that_this_command_never_produces_is_flagged_per_command() {
    // `Bump` declares `Scratched`, and `Scratch` emits it, so an aggregate-wide check would be
    // satisfied. Only the per-command check notices that `Bump` never does.
    let report = run(|| {
        vec![
            Mini::scenario("bump")
                .when(Cmd::Bump)
                .then_events([Evt::Bumped]),
            Mini::scenario("scratch")
                .when(Cmd::Scratch)
                .then_events([Evt::Scratched]),
        ]
    });
    let violation = report
        .violations
        .iter()
        .find(|v| v.kind == ViolationKind::CommandEmitNeverObserved)
        .expect("command_emit_never_observed");
    assert_eq!(violation.command.as_deref(), Some("Bump"));
}
