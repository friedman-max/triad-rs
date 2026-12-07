//! Negative tests: the gate must fail when it should, and failures must carry JSON context.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_core::prelude::*;
use triad_core::{CheckOptions, ViolationKind, check};

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
struct Counter {
    n: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
enum Cmd {
    Inc,
    Reset,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
enum Evt {
    Incremented,
    WasReset,
}

#[derive(Debug, PartialEq, Eq, Serialize, JsonSchema)]
struct Never;
impl std::fmt::Display for Never {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("never")
    }
}
impl std::error::Error for Never {}
impl DomainError for Never {
    fn code(&self) -> &'static str {
        "counter.never"
    }
}

impl Aggregate for Counter {
    const NAME: &'static str = "Counter";
    type Command = Cmd;
    type Event = Evt;
    type Error = Never;
    type Id = String;
    fn initial() -> Self {
        Self::default()
    }

    fn decide(&self, command: &Cmd, _ctx: &Ctx) -> Result<Vec<Evt>, Never> {
        Ok(match command {
            Cmd::Inc => vec![Evt::Incremented],
            // Bug on purpose: emits an event the declaration does not list for `Reset`.
            Cmd::Reset => vec![Evt::Incremented],
        })
    }

    fn evolve(&mut self, event: &Evt) {
        match event {
            Evt::Incremented => self.n += 1,
            Evt::WasReset => self.n = 0,
        }
    }

    fn declaration() -> Declaration {
        Declaration::new()
            .command(CommandDecl::new("Inc").emits(["Incremented"]))
            .command(CommandDecl::new("Reset").emits(["WasReset"]))
            .event(EventDecl::new("Incremented"))
            .event(EventDecl::new("WasReset"))
    }
}

impl Spec for Counter {
    fn scenarios() -> Vec<Scenario<Self>> {
        // Only `Inc` is covered; `Reset` has no scenario.
        vec![
            Self::scenario("inc")
                .when(Cmd::Inc)
                .then_events([Evt::Incremented]),
        ]
    }
}

#[test]
fn gate_fails_when_a_command_has_no_scenario() {
    let app = App::new("t").aggregate::<Counter>(Persistence::StateStored);
    let report = check(&app, CheckOptions::default());
    assert!(!report.passed);
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.kind == ViolationKind::CommandWithoutScenario
                && v.message.contains("Counter.Reset"))
    );
    assert_eq!(app.catalog().uncovered_commands(), ["Counter.Reset"]);
    let stub = report
        .violations
        .iter()
        .find(|v| v.kind == ViolationKind::CommandWithoutScenario)
        .and_then(|v| v.stub.as_deref())
        .expect("the violation carries a scenario stub");
    assert!(
        stub.contains("Self::scenario(") && stub.contains("Cmd::Reset"),
        "{stub}"
    );
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
struct Bad {
    n: u32,
}

impl Aggregate for Bad {
    const NAME: &'static str = "Bad";
    type Command = Cmd;
    type Event = Evt;
    type Error = Never;
    type Id = String;
    fn initial() -> Self {
        Self::default()
    }
    fn decide(&self, _c: &Cmd, _ctx: &Ctx) -> Result<Vec<Evt>, Never> {
        Ok(vec![Evt::Incremented])
    }
    fn evolve(&mut self, _e: &Evt) {}
    fn declaration() -> Declaration {
        Declaration::new()
            .command(CommandDecl::new("Reset").emits(["WasReset"]))
            .event(EventDecl::new("Incremented"))
            .event(EventDecl::new("WasReset"))
    }
}
impl Spec for Bad {
    fn scenarios() -> Vec<Scenario<Self>> {
        vec![
            Self::scenario("reset wrongly emits Incremented")
                .when(Cmd::Reset)
                .then_events([Evt::WasReset]),
        ]
    }
}

#[test]
fn undeclared_emit_and_wrong_expectation_fail_with_json_context() {
    let app = App::new("t").aggregate::<Bad>(Persistence::EventSourced);
    let report = check(&app, CheckOptions::default());
    assert!(!report.passed);
    let failed = report
        .results
        .iter()
        .find(|r| !r.passed)
        .expect("one failing scenario");
    let text = failed.failures.join(" | ");
    assert!(text.contains("declares emits"), "{text}");
    assert!(text.contains("expected events"), "{text}");
    let ctx = failed
        .context
        .as_ref()
        .expect("failures carry a JSON context");
    assert_eq!(ctx["aggregate"], "Bad");
    assert_eq!(
        ctx["steps"][0]["detail"]["command"],
        serde_json::json!("Reset")
    );
    assert!(ctx["state_before"].is_object());
    assert!(
        ctx["next"]
            .as_str()
            .unwrap()
            .starts_with("cargo run -q -p ")
            && ctx["next"]
                .as_str()
                .unwrap()
                .contains("-triad -- describe --json"),
        "{}",
        ctx["next"]
    );
    for field in [
        "scenario",
        "source",
        "given",
        "failures",
        "steps",
        "state_before",
    ] {
        assert!(ctx.get(field).is_some(), "context lacks `{field}`: {ctx}");
    }
    let detail = &ctx["steps"][0]["detail"];
    for field in [
        "command",
        "declaration",
        "expected",
        "actual",
        "state_before",
        "state_after",
    ] {
        assert!(
            detail.get(field).is_some(),
            "step detail lacks `{field}`: {detail}"
        );
    }
}

#[test]
#[should_panic(expected = "triad check failed")]
fn assert_passes_panics_with_context() {
    let app = App::new("t").aggregate::<Bad>(Persistence::EventSourced);
    triad_core::assert_passes(&app);
}

#[test]
fn duplicate_registration_is_reported_by_check() {
    let app = App::new("t")
        .aggregate::<Counter>(Persistence::EventSourced)
        .aggregate::<Counter>(Persistence::StateStored);
    let report = check(&app, CheckOptions::default());
    assert!(!report.passed);
    assert!(report.violations.iter().any(|v| {
        v.kind == ViolationKind::RegistrationError && v.message.contains("registered twice")
    }));
    let errors = app.catalog().registration_errors;
    assert!(
        errors.iter().any(|m| m.contains("registered twice")),
        "{errors:?}"
    );
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
struct Dangling {
    n: u32,
}

impl Aggregate for Dangling {
    const NAME: &'static str = "Dangling";
    type Command = Cmd;
    type Event = Evt;
    type Error = Never;
    type Id = String;
    fn initial() -> Self {
        Self::default()
    }
    fn decide(&self, _c: &Cmd, _ctx: &Ctx) -> Result<Vec<Evt>, Never> {
        Ok(vec![Evt::Incremented])
    }
    fn evolve(&mut self, _e: &Evt) {}
    fn declaration() -> Declaration {
        Declaration::new()
            .command(
                CommandDecl::new("Inc")
                    .emits(["Incremented", "Ghost"])
                    .errors(["nope"]),
            )
            .event(EventDecl::new("Incremented"))
    }
}
impl Spec for Dangling {
    fn scenarios() -> Vec<Scenario<Self>> {
        vec![
            Self::scenario("inc")
                .when(Cmd::Inc)
                .then_events([Evt::Incremented]),
        ]
    }
}

#[test]
fn dangling_declaration_references_are_reported() {
    let app = App::new("t").aggregate::<Dangling>(Persistence::EventSourced);
    let report = check(&app, CheckOptions::default());
    assert!(!report.passed);
    let dangling: Vec<_> = report
        .violations
        .iter()
        .filter(|v| v.kind == ViolationKind::DanglingReference)
        .collect();
    assert_eq!(dangling.len(), 2, "{:#?}", report.violations);
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type")]
enum InternallyTagged {
    Inc,
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
struct Unnamed {
    n: u32,
}

impl Aggregate for Unnamed {
    const NAME: &'static str = "Unnamed";
    type Command = InternallyTagged;
    type Event = Evt;
    type Error = Never;
    type Id = String;
    fn initial() -> Self {
        Self::default()
    }
    fn decide(&self, _c: &InternallyTagged, _ctx: &Ctx) -> Result<Vec<Evt>, Never> {
        Ok(vec![])
    }
    fn evolve(&mut self, _e: &Evt) {}
    fn declaration() -> Declaration {
        Declaration::new().command(CommandDecl::new("Inc"))
    }
}
impl Spec for Unnamed {
    fn scenarios() -> Vec<Scenario<Self>> {
        vec![
            Self::scenario("inc")
                .when(InternallyTagged::Inc)
                .then_no_events(),
        ]
    }
}

#[test]
fn non_externally_tagged_commands_get_a_clear_message() {
    let app = App::new("t").aggregate::<Unnamed>(Persistence::EventSourced);
    let report = check(&app, CheckOptions::default());
    assert!(!report.passed);
    let text = report.results[0].failures.join(" | ");
    assert!(text.contains("external tagging"), "{text}");
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.kind == ViolationKind::UnsupportedRepresentation)
    );
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
struct Drift {
    n: u32,
}

#[derive(Debug, PartialEq, Eq, Serialize, JsonSchema)]
struct BadCode;
impl std::fmt::Display for BadCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("bad")
    }
}
impl std::error::Error for BadCode {}
impl DomainError for BadCode {
    fn code(&self) -> &'static str {
        "Bad Code"
    }
}

impl Aggregate for Drift {
    const NAME: &'static str = "Drift";
    type Command = Cmd;
    type Event = Evt;
    type Error = BadCode;
    type Id = String;
    fn initial() -> Self {
        Self::default()
    }
    fn decide(&self, _c: &Cmd, _ctx: &Ctx) -> Result<Vec<Evt>, BadCode> {
        Ok(vec![Evt::Incremented])
    }
    fn evolve(&mut self, _e: &Evt) {}
    /// `Reset` and `WasReset` exist on the enums but are not declared; `Phantom` is declared
    /// but does not exist; the error code is malformed.
    fn declaration() -> Declaration {
        Declaration::new()
            .command(CommandDecl::new("Inc").emits(["Incremented"]))
            .command(CommandDecl::new("Phantom"))
            .event(EventDecl::new("Incremented"))
            .error(ErrorDecl::new("Bad Code"))
    }
}
impl Spec for Drift {
    fn scenarios() -> Vec<Scenario<Self>> {
        vec![
            Self::scenario("inc")
                .when(Cmd::Inc)
                .then_events([Evt::Incremented]),
            Self::scenario("inc")
                .when(Cmd::Inc)
                .then_events([Evt::Incremented]),
        ]
    }
}

#[test]
fn enum_and_declaration_drift_is_caught_in_both_directions() {
    let app = App::new("t").aggregate::<Drift>(Persistence::EventSourced);
    let report = check(&app, CheckOptions::default());
    assert!(!report.passed);
    let has = |kind: ViolationKind, needle: &str| {
        report
            .violations
            .iter()
            .any(|v| v.kind == kind && v.message.contains(needle))
    };
    assert!(has(ViolationKind::CommandNotDeclared, "Reset"));
    assert!(has(ViolationKind::EventNotDeclared, "WasReset"));
    assert!(has(ViolationKind::DeclaredWithoutVariant, "Phantom"));
    assert!(has(ViolationKind::InvalidErrorCode, "Bad Code"));
    assert!(has(ViolationKind::DuplicateScenarioName, "inc"));
    assert!(has(ViolationKind::CommandWithoutScenario, "Drift.Phantom"));
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
struct Warny {
    n: u32,
}

impl Aggregate for Warny {
    const NAME: &'static str = "Warny";
    type Command = Cmd;
    type Event = Evt;
    type Error = Never;
    type Id = String;
    fn initial() -> Self {
        Self::default()
    }
    fn decide(&self, _c: &Cmd, _ctx: &Ctx) -> Result<Vec<Evt>, Never> {
        Ok(vec![Evt::Incremented])
    }
    fn evolve(&mut self, _e: &Evt) {}
    fn declaration() -> Declaration {
        Declaration::new()
            .command(CommandDecl::new("Inc").emits(["Incremented"]))
            .command(CommandDecl::new("Reset").emits(["Incremented"]))
            .event(EventDecl::new("Incremented"))
            .event(EventDecl::new("WasReset"))
    }
}
impl Spec for Warny {
    fn scenarios() -> Vec<Scenario<Self>> {
        vec![
            Self::scenario("inc")
                .when(Cmd::Inc)
                .then_events([Evt::Incremented]),
            Self::scenario("reset")
                .when(Cmd::Reset)
                .then_events([Evt::Incremented]),
        ]
    }
}

#[test]
fn warnings_fail_only_in_strict_mode() {
    let app = App::new("t").aggregate::<Warny>(Persistence::EventSourced);
    let lenient = check(&app, CheckOptions::lenient());
    assert!(lenient.passed, "{:#?}", lenient.violations);
    assert!(
        lenient
            .violations
            .iter()
            .any(|v| v.kind == ViolationKind::EventNeverEmitted && v.message.contains("WasReset"))
    );
    let strict = check(&app, CheckOptions::strict());
    assert!(!strict.passed);
}

#[test]
fn assert_passes_is_strict_and_fails_on_warnings_only() {
    let app = App::new("t").aggregate::<Warny>(Persistence::EventSourced);
    let err = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        triad_core::assert_passes(&app)
    }));
    assert!(err.is_err(), "assert_passes must fail a warnings-only app");
    triad_core::assert_passes_with(&app, CheckOptions::lenient());
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
struct NoScenario {
    n: u32,
}

impl Projection for NoScenario {
    const NAME: &'static str = "NoScenario";
    fn reads() -> &'static [&'static str] {
        &["Item.Added"]
    }
    fn key(record: &RecordedEvent) -> Option<String> {
        Some(record.stream_id.clone())
    }
    fn apply(row: Option<Self>, _record: &RecordedEvent) -> Result<Option<Self>, String> {
        Ok(row)
    }
    fn scenarios() -> Vec<ProjectionScenario<Self>> {
        Vec::new()
    }
}

#[test]
fn gate_flags_a_projection_and_a_query_without_scenarios() {
    let query = QueryDecl::new("Nope")
        .reads::<NoScenario>()
        .param("id")
        .route("/nope/{id}")
        .select(
            |rows: &std::collections::BTreeMap<String, NoScenario>,
             _params: &serde_json::Map<String, serde_json::Value>| {
                rows.values().next().cloned().ok_or(QueryError::NotFound)
            },
        );
    let app = App::new("gate")
        .projection::<NoScenario>(Lifecycle::Background)
        .query(query);
    let report = check(&app, CheckOptions::lenient());
    assert!(!report.passed);
    assert!(
        report
            .violations
            .iter()
            .any(|violation| violation.kind == ViolationKind::ProjectionWithoutScenario)
    );
    assert!(
        report
            .violations
            .iter()
            .any(|violation| violation.kind == ViolationKind::QueryWithoutScenario)
    );
}

#[test]
fn gate_refuses_a_query_parameter_that_names_an_unknown_aggregate() {
    let query = QueryDecl::new("Nope")
        .reads::<NoScenario>()
        .param("id")
        .param_id_of("id", "Ghost")
        .route("/nope/{id}")
        .select(
            |rows: &std::collections::BTreeMap<String, NoScenario>,
             _params: &serde_json::Map<String, serde_json::Value>| {
                rows.values().next().cloned().ok_or(QueryError::NotFound)
            },
        );
    let app = App::new("gate")
        .projection::<NoScenario>(Lifecycle::Background)
        .query(query);
    let report = check(&app, CheckOptions::lenient());
    let dangling = report
        .violations
        .iter()
        .find(|violation| violation.kind == ViolationKind::DanglingReference)
        .expect("an unknown aggregate is a dangling reference");
    assert!(dangling.message.contains("`Ghost`"), "{}", dangling.message);
}
