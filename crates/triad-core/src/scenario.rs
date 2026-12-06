//! Given/when/then scenarios as data.

use std::panic::Location;

use serde::Serialize;
use serde_json::{Value, json};

use crate::aggregate::{Aggregate, Ctx, Declaration, DomainError, Invariant, check_invariants};
use crate::catalog::{CtxModel, ScenarioModel, StepModel};
use crate::naming::{
    round_trip_json, round_trip_typed, schema_variant_names, variant_name, variant_name_or_unknown,
};
use crate::schema::schema_for;

/// One expectation attached to a step.
enum Expect<A: Aggregate> {
    Events(Vec<A::Event>),
    NoEvents,
    Error(String),
    StateEq(Value),
    State {
        label: String,
        holds: Box<dyn Fn(&A) -> bool + Send + Sync>,
    },
    /// Block behavior phrases. `rejections` is `(code, http status, hint)`.
    Phrases {
        phrases: Vec<String>,
        rejections: Vec<(String, u16, String)>,
    },
}

struct Step<A: Aggregate> {
    ctx: Ctx,
    command: A::Command,
    expect: Vec<Expect<A>>,
}

/// A given/when/then example. Runs as a test, is listed in the catalog, and can be rendered
/// as Gherkin. Build it with [`Spec::scenario`](crate::aggregate::Spec::scenario) (or [`Scenario::new`] in helpers); each `when` starts a step and the `then_*` calls
/// after it attach to that step. State carries forward from step to step.
pub struct Scenario<A: Aggregate> {
    name: String,
    source: &'static Location<'static>,
    given: Vec<A::Event>,
    /// Context for the *next* `when` (and, by carry-forward, every step after it).
    next_ctx: Ctx,
    /// `at`/`as_actor` was called after the last `when` with no `when` following it.
    ctx_unused: bool,
    steps: Vec<Step<A>>,
    build_errors: Vec<String>,
}

impl<A: Aggregate> Scenario<A> {
    /// Starts a scenario. Records the caller's `file:line` for the catalog. Helper functions
    /// that construct scenarios for you should themselves be `#[track_caller]`.
    #[track_caller]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            source: Location::caller(),
            given: Vec::new(),
            next_ctx: Ctx::default(),
            ctx_unused: false,
            steps: Vec::new(),
            build_errors: Vec::new(),
        }
    }

    /// Past events that build the starting state.
    #[must_use]
    pub fn given(mut self, events: impl IntoIterator<Item = A::Event>) -> Self {
        if !self.steps.is_empty() {
            self.build_errors
                .push("`given` was called after `when`; put all `given` calls first".to_owned());
        }
        self.given.extend(events);
        self
    }

    /// Sets the clock passed to `decide` from the **next** `when` on (later steps inherit it
    /// until changed). Write it before the `when` it applies to:
    /// `.at(1_000).when(..).then_..(..).at(2_000).when(..)`. Calling it after the last step is
    /// a failure, because it would have no effect.
    #[must_use]
    pub fn at(mut self, now_ms: i64) -> Self {
        self.record_ctx_placement();
        self.next_ctx.now_ms = now_ms;
        self
    }

    /// Sets the actor passed to `decide` from the **next** `when` on; same rules as [`Scenario::at`].
    #[must_use]
    pub fn as_actor(mut self, actor: impl Into<String>) -> Self {
        self.record_ctx_placement();
        self.next_ctx.actor = Some(actor.into());
        self
    }

    /// Sets the tenant (a role, for an app that keeps one in [`Ctx::tenant`]) from the **next**
    /// `when` on; same placement rules as [`Scenario::at`].
    #[must_use]
    pub fn as_tenant(mut self, tenant: impl Into<String>) -> Self {
        self.record_ctx_placement();
        self.next_ctx.tenant = Some(tenant.into());
        self
    }

    fn record_ctx_placement(&mut self) {
        if let Some(step) = self.steps.last() {
            if step.expect.is_empty() {
                self.build_errors.push(
                    "`at`/`as_actor` was called between `when` and `then_*`; put it before the `when` it applies to"
                        .to_owned(),
                );
            } else {
                self.ctx_unused = true;
            }
        }
    }

    /// Starts a step: the command under test.
    #[must_use]
    pub fn when(mut self, command: A::Command) -> Self {
        // The clock and actor carry forward from step to step until the next `.at`/`.as_actor`.
        self.ctx_unused = false;
        self.steps.push(Step {
            ctx: self.next_ctx.clone(),
            command,
            expect: Vec::new(),
        });
        self
    }

    /// Expects exactly these events, in order.
    #[must_use]
    pub fn then_events(self, events: impl IntoIterator<Item = A::Event>) -> Self {
        self.expect("then_events", Expect::Events(events.into_iter().collect()))
    }

    /// Expects the command to succeed without emitting events.
    #[must_use]
    pub fn then_no_events(self) -> Self {
        self.expect("then_no_events", Expect::NoEvents)
    }

    /// Expects rejection with this error code (also implies no events).
    #[must_use]
    pub fn then_error(self, code: impl Into<String>) -> Self {
        self.expect("then_error", Expect::Error(code.into()))
    }

    /// Checks a block behavior's phrases against `decide`, the state and the declared HTTP mapping.
    #[must_use]
    pub(crate) fn then_phrases(
        self,
        phrases: Vec<String>,
        rejections: Vec<(String, u16, String)>,
    ) -> Self {
        self.expect(
            "then_phrases",
            Expect::Phrases {
                phrases,
                rejections,
            },
        )
    }

    /// Replaces the recorded call site. Block behaviors use the `.behaviors` line, because the
    /// phrase list is built inside a closure and `Location::caller` would otherwise name the
    /// framework.
    #[must_use]
    pub(crate) fn with_source(mut self, source: &'static Location<'static>) -> Self {
        self.source = source;
        self
    }

    /// Expects the state after the step to equal `expected` (compared as JSON; the expected
    /// state appears in the catalog and in failure context).
    #[must_use]
    pub fn then_state_eq(self, expected: &A) -> Self {
        let json = to_json(expected);
        self.expect("then_state_eq", Expect::StateEq(json))
    }

    /// Expects a predicate over the state after the step. Only the label reaches the catalog;
    /// prefer [`Scenario::then_state_eq`] when the full state is easy to write.
    #[must_use]
    pub fn then_state(
        self,
        label: impl Into<String>,
        holds: impl Fn(&A) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.expect(
            "then_state",
            Expect::State {
                label: label.into(),
                holds: Box::new(holds),
            },
        )
    }

    fn expect(mut self, what: &str, expectation: Expect<A>) -> Self {
        match self.steps.last_mut() {
            Some(step) => step.expect.push(expectation),
            None => self
                .build_errors
                .push(format!("`{what}` was called before `when`")),
        }
        self
    }

    pub(crate) fn to_model(&self) -> ScenarioModel {
        let default_ctx = Ctx::default();
        ScenarioModel {
            name: self.name.clone(),
            source: format!("{}:{}", self.source.file(), self.source.line()),
            kind: "command".to_owned(),
            given: self.given.iter().map(to_json).collect(),
            steps: self
                .steps
                .iter()
                .map(|step| StepModel {
                    command: variant_name(&step.command),
                    when: to_json(&step.command),
                    ctx: (step.ctx != default_ctx).then(|| CtxModel {
                        now_ms: step.ctx.now_ms,
                        actor: step.ctx.actor.clone(),
                        tenant: step.ctx.tenant.clone(),
                        aggregate_id: step.ctx.aggregate_id.clone(),
                        correlation_id: step.ctx.correlation_id.clone(),
                        causation_id: step.ctx.causation_id.clone(),
                    }),
                    then: step.expect.iter().map(Expect::to_json).collect(),
                })
                .collect(),
        }
    }

    pub(crate) fn panicked_result(&self, message: &str, runner: &str) -> ScenarioResult {
        ScenarioResult::panicked(
            A::NAME,
            &self.name,
            &format!("{}:{}", self.source.file(), self.source.line()),
            message,
            runner,
        )
    }

    /// Executes the scenario with full enforcement of declarations and invariants.
    pub(crate) fn run(&self, runner: &str) -> ScenarioResult {
        let declaration = A::declaration();
        let invariants = A::invariants();
        let mut failures: Vec<String> = self.build_errors.clone();
        if self.ctx_unused {
            failures.push(
                "`at`/`as_actor` was called after the last step, so it has no effect; put it before the `when` it applies to"
                    .to_owned(),
            );
        }
        let mut result = ScenarioResult {
            aggregate: A::NAME.to_owned(),
            scenario: self.name.clone(),
            source: format!("{}:{}", self.source.file(), self.source.line()),
            commands: Vec::new(),
            passed: false,
            failures: Vec::new(),
            emitted_events: Vec::new(),
            errors_observed: Vec::new(),
            command_errors: Vec::new(),
            command_emits: Vec::new(),
            failed_step: None,
            context: None,
        };
        if self.name.trim().is_empty() {
            failures.push("scenario name must not be empty".to_owned());
        }
        let command_names = schema_variant_names(&schema_for::<A::Command>());
        let event_names = schema_variant_names(&schema_for::<A::Event>());

        let mut state = A::initial();
        if let Err(v) = check_invariants(&state, &invariants, None) {
            failures.push(format!(
                "initial state violates invariant `{}`",
                v.invariant
            ));
        }
        for (index, event) in self.given.iter().enumerate() {
            if let Err(e) = round_trip_typed(event) {
                failures.push(format!("`given` event #{index} does not round-trip: {e}"));
            }
            state.evolve(event);
            if let Err(v) = check_invariants(&state, &invariants, Some(index)) {
                failures.push(format!(
                    "`given` history violates invariant `{}` after event #{index}",
                    v.invariant
                ));
                break;
            }
        }
        let state_before = to_json(&state);

        if self.steps.is_empty() {
            failures.push("scenario has no `when` command".to_owned());
        }
        let multi = self.steps.len() > 1;
        let mut step_contexts = Vec::new();
        for (index, step) in self.steps.iter().enumerate() {
            let prefix = if multi {
                format!("step {}: ", index + 1)
            } else {
                String::new()
            };
            let mut step_failures = Vec::new();
            let names = Names {
                commands: command_names.as_deref(),
                events: event_names.as_deref(),
            };
            let context = self.run_step(
                step,
                &mut state,
                &declaration,
                &invariants,
                names,
                &mut step_failures,
                &mut result,
            );
            let step_failed = !step_failures.is_empty();
            failures.extend(step_failures.into_iter().map(|f| format!("{prefix}{f}")));
            step_contexts.push(json!({ "step": index + 1, "detail": context }));
            if step_failed {
                // Later steps would run against an untrustworthy state; stop here.
                result.failed_step = Some(index + 1);
                break;
            }
        }

        result.passed = failures.is_empty();
        if !result.passed {
            result.context = Some(json!({
                "aggregate": A::NAME,
                "scenario": self.name,
                "source": result.source,
                "rust_types": {
                    "command": std::any::type_name::<A::Command>(),
                    "event": std::any::type_name::<A::Event>(),
                },
                "given": self.given.iter().map(to_json).collect::<Vec<_>>(),
                "state_before": state_before,
                "steps": step_contexts,
                "failures": failures,
                "next": format!(
                    "{runner} describe --json --no-schemas --aggregate {}",
                    A::NAME
                ),
            }));
        }
        result.failures = failures;
        result
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "internal; bundling would only add indirection"
    )]
    fn run_step(
        &self,
        step: &Step<A>,
        state: &mut A,
        declaration: &Declaration,
        invariants: &[Invariant<A>],
        names: Names<'_>,
        failures: &mut Vec<String>,
        result: &mut ScenarioResult,
    ) -> Value {
        let command = &step.command;
        if let Err(e) = round_trip_json(command) {
            failures.push(format!("command does not round-trip: {e}"));
        }
        if has_contradiction(&step.expect) {
            failures.push(
                "contradictory expectations: `then_error` cannot be combined with \
                 `then_events`/`then_no_events`/`then_state*`"
                    .to_owned(),
            );
        }
        if step.expect.is_empty() {
            failures.push("step has no `then_*` expectation".to_owned());
        } else if !step.expect.iter().any(Expect::is_outcome) {
            failures.push(
                "step only has `then_state*` expectations; add `then_events`, `then_no_events` \
                 or `then_error` so the outcome itself is asserted"
                    .to_owned(),
            );
        }
        let command_name = variant_name_or_unknown(command);
        let name_is_real = names
            .commands
            .is_some_and(|known| known.contains(&command_name));
        if variant_name(command).is_none() || !name_is_real {
            failures.push(UNNAMED_HINT.to_owned());
        }
        result.commands.push(command_name.clone());
        let command_decl = declaration.commands.iter().find(|c| c.name == command_name);
        if command_decl.is_none() && name_is_real {
            failures.push(format!(
                "command `{command_name}` is not declared in `{}::declaration()`",
                A::NAME
            ));
        }

        let first = state.decide(command, &step.ctx);
        let second = state.decide(command, &step.ctx);
        if outcome_json::<A>(&first) != outcome_json::<A>(&second) {
            failures.push(
                "`decide` is not deterministic: two calls with identical inputs differ \
                 (clock, randomness or interior mutability?)"
                    .to_owned(),
            );
        }

        let state_before_step = to_json(state);
        let (actual, state_after) = match first {
            Ok(events) => {
                for event in &events {
                    if let Err(e) = round_trip_typed(event) {
                        failures.push(format!("emitted event does not round-trip: {e}"));
                    }
                    let name = variant_name_or_unknown(event);
                    if variant_name(event).is_none()
                        || !names.events.is_some_and(|known| known.contains(&name))
                    {
                        failures.push(UNNAMED_HINT.to_owned());
                    }
                    if !declaration.events.iter().any(|e| e.name == name) {
                        failures.push(format!("event `{name}` is not declared"));
                    }
                    if let Some(decl) = command_decl {
                        if !decl.emits.contains(&name.as_str()) {
                            failures.push(format!(
                                "command `{command_name}` emitted `{name}` but declares emits {:?}",
                                decl.emits
                            ));
                        }
                    }
                    result.command_emits.push(format!("{command_name}>{name}"));
                    result.emitted_events.push(name);
                }
                let mut after = state.clone();
                for (index, event) in events.iter().enumerate() {
                    after.evolve(event);
                    if let Err(v) = check_invariants(&after, invariants, Some(index)) {
                        failures.push(format!(
                            "invariant `{}` violated after emitted event #{index}",
                            v.invariant
                        ));
                        break;
                    }
                }
                if let Err(e) = round_trip_json(&after) {
                    failures.push(format!(
                        "state does not round-trip (needed for StateStored): {e}"
                    ));
                }
                self.check_expectations(step, Ok(&events), &after, failures);
                let actual = json!({ "events": events.iter().map(to_json).collect::<Vec<_>>() });
                *state = after;
                (actual, to_json(state))
            }
            Err(error) => {
                let code = error.code();
                result.errors_observed.push(code.to_owned());
                result.command_errors.push(format!("{command_name}/{code}"));
                if !declaration.errors.iter().any(|e| e.code == code) {
                    failures.push(format!("error `{code}` is not declared"));
                }
                if let Some(decl) = command_decl {
                    if !decl.errors.contains(&code) {
                        failures.push(format!(
                            "command `{command_name}` returned `{code}` but declares errors {:?}",
                            decl.errors
                        ));
                    }
                }
                self.check_expectations(step, Err(code), state, failures);
                (
                    json!({ "error": code, "message": error.to_string(), "details": to_json(&error) }),
                    to_json(state),
                )
            }
        };

        json!({
            "command": to_json(command),
            "ctx": { "now_ms": step.ctx.now_ms, "actor": step.ctx.actor },
            "declaration": command_decl.map(|c| json!({ "emits": c.emits, "errors": c.errors })),
            "state_before": state_before_step,
            "expected": step.expect.iter().map(Expect::to_json).collect::<Vec<_>>(),
            "actual": actual,
            "state_after": state_after,
        })
    }

    fn check_expectations(
        &self,
        step: &Step<A>,
        outcome: Result<&[A::Event], &str>,
        state_after: &A,
        failures: &mut Vec<String>,
    ) {
        for expectation in &step.expect {
            match (expectation, outcome) {
                (Expect::Events(want), Ok(got)) if want.as_slice() != got => {
                    failures.push(format!("expected events {want:?}, got {got:?}"));
                }
                (Expect::Events(want), Err(code)) => {
                    failures.push(format!("expected events {want:?}, got error `{code}`"));
                }
                (Expect::NoEvents, Ok(got)) if !got.is_empty() => {
                    failures.push(format!("expected no events, got {got:?}"));
                }
                (Expect::NoEvents, Err(code)) => {
                    failures.push(format!("expected no events, got error `{code}`"));
                }
                (Expect::Error(want), Ok(got)) => {
                    failures.push(format!("expected error `{want}`, got events {got:?}"));
                }
                (Expect::Error(want), Err(code)) if want != code => {
                    failures.push(format!("expected error `{want}`, got `{code}`"));
                }
                (Expect::StateEq(want), Ok(_)) if *want != to_json(state_after) => {
                    failures.push(format!(
                        "expected state {want}, got {}",
                        to_json(state_after)
                    ));
                }
                (Expect::State { label, holds }, Ok(_)) if !holds(state_after) => {
                    failures.push(format!(
                        "state expectation `{label}` failed: {state_after:?}"
                    ));
                }
                (Expect::StateEq(_) | Expect::State { .. }, Err(code)) => {
                    failures.push(format!(
                        "state expectation needs success, got error `{code}`"
                    ));
                }
                (
                    Expect::Phrases {
                        phrases,
                        rejections,
                    },
                    outcome,
                ) => {
                    let (events, error) = match outcome {
                        Ok(events) => (events.iter().map(to_json).collect::<Vec<_>>(), None),
                        Err(code) => (Vec::new(), Some(code)),
                    };
                    let state = to_json(state_after);
                    let (status, body) =
                        crate::blocks::response_for(&events, &state, error, rejections);
                    failures.extend(crate::blocks::check_outcome(
                        phrases,
                        &events,
                        &state,
                        error,
                        Some((status, &body)),
                    ));
                }
                _ => {}
            }
        }
    }
}

const UNNAMED_HINT: &str = "cannot determine the variant name: commands and events must be \
    enums using serde's default external tagging (no `#[serde(tag = ..)]`, `untagged` or \
    `flatten`); a name like `type` usually means an internally tagged enum";

fn has_contradiction<A: Aggregate>(expect: &[Expect<A>]) -> bool {
    let has_error = expect.iter().any(|e| matches!(e, Expect::Error(_)));
    let has_success = expect.iter().any(|e| {
        matches!(
            e,
            Expect::Events(_) | Expect::NoEvents | Expect::StateEq(_) | Expect::State { .. }
        )
    });
    has_error && has_success
}

fn outcome_json<A: Aggregate>(outcome: &Result<Vec<A::Event>, A::Error>) -> Value {
    match outcome {
        Ok(events) => json!({ "events": events.iter().map(to_json).collect::<Vec<_>>() }),
        Err(error) => json!({ "error": error.code(), "details": to_json(error) }),
    }
}

impl<A: Aggregate> Expect<A> {
    /// Events / no events / error: the expectations that assert the outcome itself.
    fn is_outcome(&self) -> bool {
        matches!(
            self,
            Self::Events(_) | Self::NoEvents | Self::Error(_) | Self::Phrases { .. }
        )
    }

    fn to_json(&self) -> Value {
        match self {
            Self::Events(events) => {
                json!({ "events": events.iter().map(to_json).collect::<Vec<_>>() })
            }
            Self::NoEvents => json!({ "events": [] }),
            Self::Error(code) => json!({ "error": code }),
            Self::StateEq(state) => json!({ "state_eq": state }),
            Self::State { label, .. } => json!({ "state": label }),
            Self::Phrases { phrases, .. } => json!({ "phrases": phrases }),
        }
    }
}

fn to_json<T: Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or_else(|e| json!({ "serialization_error": e.to_string() }))
}

/// Variant names read from the command/event JSON Schemas (`None` = unsupported representation).
#[derive(Clone, Copy)]
struct Names<'a> {
    commands: Option<&'a [String]>,
    events: Option<&'a [String]>,
}

impl ScenarioResult {
    /// A failed result for a scenario whose user code panicked.
    pub(crate) fn panicked(
        aggregate: &str,
        scenario: &str,
        source: &str,
        message: &str,
        runner: &str,
    ) -> Self {
        let failure = format!("user code panicked: {message}");
        Self {
            aggregate: aggregate.to_owned(),
            scenario: scenario.to_owned(),
            source: source.to_owned(),
            commands: Vec::new(),
            passed: false,
            failures: vec![failure.clone()],
            emitted_events: Vec::new(),
            errors_observed: Vec::new(),
            command_errors: Vec::new(),
            command_emits: Vec::new(),
            failed_step: None,
            context: Some(json!({
                "aggregate": aggregate,
                "scenario": scenario,
                "source": source,
                "panic": message,
                "failures": [failure],
                "hint": "a panic in decide/evolve/an invariant/a closure aborts the scenario; \
                         overflow in arithmetic is the usual cause (use checked_/saturating_ ops)",
                "next": format!("{runner} describe --json --no-schemas --aggregate {aggregate}"),
            })),
        }
    }
}

/// Outcome of running one scenario. Failures carry a JSON context for agents.
#[derive(Clone, Debug, Serialize)]
pub struct ScenarioResult {
    /// Aggregate name.
    pub aggregate: String,
    /// Scenario name.
    pub scenario: String,
    /// `file:line` where the scenario is defined.
    pub source: String,
    /// Command variants exercised, one per step.
    pub commands: Vec<String>,
    /// Whether every check passed.
    pub passed: bool,
    /// Human-readable failures.
    pub failures: Vec<String>,
    /// Names of events actually emitted (across steps).
    pub emitted_events: Vec<String>,
    /// Error codes actually returned (across steps).
    pub errors_observed: Vec<String>,
    /// `Command/error.code` pairs actually observed (per-command coverage).
    pub command_errors: Vec<String>,
    /// `Command>Event` pairs actually emitted (per-command coverage).
    pub command_emits: Vec<String>,
    /// 1-based index of the step that failed first, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed_step: Option<usize>,
    /// Structured context for agents; present only for failing scenarios.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<Value>,
}
