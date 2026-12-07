//! Runs every scenario and enforces the coverage gate.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::app::App;
use crate::catalog::{AggregateModel, Catalog};
use crate::naming::{
    VariantShape, command_struct_fields, is_pascal_case, is_valid_error_code, schema_variant_names,
    variant_shape,
};
use crate::scenario::ScenarioResult;

/// Options for [`check`].
#[derive(Clone, Copy, Debug, Default)]
#[non_exhaustive]
pub struct CheckOptions {
    /// Treat warnings (unexercised errors, never-emitted events) as failures.
    pub strict: bool,
}

impl CheckOptions {
    /// Warnings are reported but do not fail the check.
    #[must_use]
    pub fn lenient() -> Self {
        Self { strict: false }
    }

    /// Warnings fail the check.
    #[must_use]
    pub fn strict() -> Self {
        Self { strict: true }
    }
}

/// Severity of a violation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Fails the check.
    Error,
    /// Reported; fails only in strict mode.
    Warning,
}

/// The closed set of things `check` can report. Published so agents can handle each one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ViolationKind {
    /// Two registrations of the same aggregate name (or other registry problem).
    RegistrationError,
    /// A scenario failed; see `message` and the JSON context.
    ScenarioFailed,
    /// A declared command has no scenario.
    CommandWithoutScenario,
    /// A command enum variant exists but is missing from `declaration()`.
    CommandNotDeclared,
    /// An event enum variant exists but is missing from `declaration()`.
    EventNotDeclared,
    /// `declaration()` lists a command or event that has no enum variant.
    DeclaredWithoutVariant,
    /// The command/event enum is not an externally tagged serde enum.
    UnsupportedRepresentation,
    /// `emits`/`errors` of a command refers to something not declared.
    DanglingReference,
    /// An error code does not match `^[a-z][a-z0-9_]*\.[a-z][a-z0-9_]*$`.
    InvalidErrorCode,
    /// The same error code is declared by two aggregates (or twice in one).
    DuplicateErrorCode,
    /// Two scenarios of one aggregate share a name.
    DuplicateScenarioName,
    /// A declared error code is never returned by any scenario.
    ErrorNeverExercised,
    /// A declared event is never emitted by any scenario.
    EventNeverEmitted,
    /// The app registers no aggregate at all (probably a forgotten `.aggregate::<X>()`).
    NoAggregates,
    /// A registered aggregate has no scenarios.
    AggregateWithoutScenarios,
    /// The same command or event is declared twice.
    DuplicateDeclaration,
    /// An aggregate, command or event name is not `PascalCase`.
    InvalidName,
    /// An error code uses the framework-reserved `triad.` namespace.
    ReservedErrorCode,
    /// The error enum has a different number of variants than declared error codes.
    ErrorDeclarationMismatch,
    /// A scenario name is still an unedited stub (`TODO`, `TODO …`, or `TODO:…`).
    TodoScenarioName,
    /// A command declares an error that is returned, but never by a scenario of that command.
    CommandErrorNeverExercised,
    /// A command declares an event that is emitted, but never by a scenario of that command.
    CommandEmitNeverObserved,
    /// An `Aggregate`/`Spec` associated function (`declaration`, `scenarios`, `invariants`,
    /// `state_schema`, or a `JsonSchema` impl) panicked while the model was built.
    SpecPanicked,
    /// A stored event (or an opted-in state schema) changed in a way that existing rows will
    /// not deserialize, and no upcaster or `#[serde(default)]` covers the change.
    EventBreakingChange,
    /// A projection has no scenario.
    ProjectionWithoutScenario,
    /// A projection lists an event that none of its scenarios give.
    ProjectionEventNeverSeen,
    /// A projection's row schema changed relative to a previous catalog (`check --against`).
    ProjectionRowChanged,
    /// A query has no scenario.
    QueryWithoutScenario,
    /// A query does not name a registered projection, or has no `select` function.
    QueryNotExecutable,
    /// Two queries share a name.
    DuplicateQuery,
    /// A routed command or a block query has no scenario for one of its HTTP statuses.
    StatusUncovered,
    /// A process block has no behavior.
    ProcessWithoutScenario,
}

/// A problem found by [`check`].
#[derive(Clone, Debug, Serialize)]
pub struct Violation {
    /// What kind of problem.
    pub kind: ViolationKind,
    /// Severity.
    pub severity: Severity,
    /// Aggregate involved, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aggregate: Option<String>,
    /// Command involved, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Scenario involved, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scenario: Option<String>,
    /// `file:line` to open first, if known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// What to do about it.
    pub message: String,
    /// A ready-to-paste starting point, if one exists (e.g. a scenario skeleton).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stub: Option<String>,
}

impl Violation {
    fn new(kind: ViolationKind, severity: Severity, message: String) -> Self {
        Self {
            kind,
            severity,
            aggregate: None,
            command: None,
            scenario: None,
            source: None,
            message,
            stub: None,
        }
    }
    pub(crate) fn error(kind: ViolationKind, message: String) -> Self {
        Self::new(kind, Severity::Error, message)
    }
    pub(crate) fn warning(kind: ViolationKind, message: String) -> Self {
        Self::new(kind, Severity::Warning, message)
    }
    pub(crate) fn aggregate(mut self, name: &str) -> Self {
        self.aggregate = Some(name.to_owned());
        self
    }
    fn command(mut self, name: &str) -> Self {
        self.command = Some(name.to_owned());
        self
    }
    fn scenario(mut self, name: &str, source: &str) -> Self {
        self.scenario = Some(name.to_owned());
        self.source = Some(source.to_owned());
        self
    }
}

/// What the scenarios actually did (as opposed to what was declared). Entries are qualified by
/// aggregate: `Account.Withdraw`, `Account.Withdrawn`, `Account/account.not_open`.
#[derive(Clone, Debug, Default, Serialize)]
pub struct MeasuredCoverage {
    /// Commands actually executed by a scenario step.
    pub commands_executed: Vec<String>,
    /// Events actually emitted.
    pub events_emitted: Vec<String>,
    /// Error codes actually returned.
    pub errors_observed: Vec<String>,
    /// `Aggregate.Command/error.code` pairs actually returned (per-command coverage).
    pub command_errors_observed: Vec<String>,
    /// `Aggregate.Command>Event` pairs actually emitted (per-command coverage).
    pub command_emits_observed: Vec<String>,
}

/// Result of [`check`].
#[derive(Clone, Debug, Serialize)]
pub struct CheckReport {
    /// Hash of the static model the results belong to.
    pub model_hash: String,
    /// `true` when there are no failing violations.
    pub passed: bool,
    /// Number of scenarios run.
    pub scenarios_run: usize,
    /// Number of failed scenarios.
    pub scenarios_failed: usize,
    /// Violations (errors and warnings).
    pub violations: Vec<Violation>,
    /// Measured coverage.
    pub measured: MeasuredCoverage,
    /// Per-scenario results; only failures carry a JSON `context`.
    pub results: Vec<ScenarioResult>,
}

/// Runs all scenarios, checks declarations and invariants, and applies the coverage gate.
///
/// The gate fails if any declared command has no scenario, if an enum variant is missing from
/// the declaration (or vice versa), if a scenario fails, or if naming rules are broken.
pub fn check(app: &App, options: CheckOptions) -> CheckReport {
    let catalog = app.catalog();
    let results = app.run_all();
    let mut violations = Vec::new();

    if catalog.aggregates.is_empty() && app.registration_errors().is_empty() {
        violations.push(Violation::error(
            ViolationKind::NoAggregates,
            format!(
                "app `{}` registers no aggregate; did you forget `.aggregate::<X>(Persistence::..)`? \
                 An aggregate that is not registered is never tested.",
                catalog.app
            ),
        ));
    }
    for aggregate in &catalog.aggregates {
        if let Some(message) = &aggregate.build_error {
            violations.push(
                Violation::error(
                    ViolationKind::SpecPanicked,
                    format!(
                        "an associated function of `{}` panicked while the model was built: {message}",
                        aggregate.name
                    ),
                )
                .aggregate(&aggregate.name),
            );
        }
    }
    for message in app.registration_errors() {
        violations.push(Violation::error(
            ViolationKind::RegistrationError,
            message.clone(),
        ));
    }
    for result in results.iter().filter(|r| !r.passed) {
        let mut violation = Violation::error(
            ViolationKind::ScenarioFailed,
            format!(
                "scenario `{}` ({}) failed: {}",
                result.scenario,
                result.source,
                result.failures.join("; ")
            ),
        )
        .aggregate(&result.aggregate)
        .scenario(&result.scenario, &result.source);
        let failing_command = result
            .failed_step
            .and_then(|step| result.commands.get(step - 1))
            .or_else(|| result.commands.first());
        if let Some(command) = failing_command {
            violation = violation.command(command);
        }
        violations.push(violation);
    }
    for aggregate in &catalog.aggregates {
        if aggregate.scenarios.is_empty() {
            violations.push(
                Violation::error(
                    ViolationKind::AggregateWithoutScenarios,
                    format!(
                        "aggregate `{}` has no scenarios; add some to `Spec::scenarios()`",
                        aggregate.name
                    ),
                )
                .aggregate(&aggregate.name),
            );
        }
        check_declaration(aggregate, &mut violations);
        check_naming(aggregate, &mut violations);
        check_uncovered(aggregate, &mut violations);
    }
    check_duplicate_error_codes(&catalog, &mut violations);
    check_projections(&catalog, &mut violations);
    check_queries(&catalog, &mut violations);
    check_block_http(&catalog, &mut violations);

    let measured = measure(&results);
    check_unexercised(&catalog, &measured, &mut violations);

    let failing = violations.iter().any(|v| {
        v.severity == Severity::Error || (options.strict && v.severity == Severity::Warning)
    });
    CheckReport {
        model_hash: catalog.model_hash,
        passed: !failing,
        scenarios_run: results.len(),
        scenarios_failed: results.iter().filter(|r| !r.passed).count(),
        violations,
        measured,
        results,
    }
}

fn check_declaration(aggregate: &AggregateModel, violations: &mut Vec<Violation>) {
    let name = aggregate.name.as_str();
    for command in &aggregate.commands {
        for event in &command.emits {
            if !aggregate.events.iter().any(|e| &e.name == event) {
                violations.push(
                    Violation::error(
                        ViolationKind::DanglingReference,
                        format!(
                            "command `{}` lists event `{event}` in `emits` but `{name}::declaration()` does not declare that event",
                            command.name
                        ),
                    )
                    .aggregate(name)
                    .command(&command.name),
                );
            }
        }
        for code in &command.errors {
            if !aggregate.errors.iter().any(|e| &e.code == code) {
                violations.push(
                    Violation::error(
                        ViolationKind::DanglingReference,
                        format!(
                            "command `{}` lists error `{code}` in `errors` but `{name}::declaration()` does not declare that error",
                            command.name
                        ),
                    )
                    .aggregate(name)
                    .command(&command.name),
                );
            }
        }
    }

    let Some(schemas) = &aggregate.schemas else {
        return;
    };
    if let Some(variants) = schema_variant_names(&schemas.error) {
        if variants.len() != aggregate.errors.len() {
            violations.push(
                Violation::warning(
                    ViolationKind::ErrorDeclarationMismatch,
                    format!(
                        "the error enum of `{name}` has {} variants but {} error codes are declared; \
                         every error variant a `decide` can return needs an `ErrorDecl`",
                        variants.len(),
                        aggregate.errors.len()
                    ),
                )
                .aggregate(name),
            );
        }
    }
    let variant_sets = [
        (
            "command",
            &schemas.command,
            aggregate
                .commands
                .iter()
                .map(|c| c.name.clone())
                .collect::<Vec<_>>(),
            ViolationKind::CommandNotDeclared,
        ),
        (
            "event",
            &schemas.event,
            aggregate
                .events
                .iter()
                .map(|e| e.name.clone())
                .collect::<Vec<_>>(),
            ViolationKind::EventNotDeclared,
        ),
    ];
    for (what, schema, declared, missing_kind) in variant_sets {
        let Some(variants) = schema_variant_names(schema) else {
            violations.push(
                Violation::error(
                    ViolationKind::UnsupportedRepresentation,
                    format!(
                        "the {what} enum of `{name}` is not an externally tagged serde enum \
                         (no `#[serde(tag = ..)]`/`untagged`/`flatten`), so its variants cannot be listed"
                    ),
                )
                .aggregate(name),
            );
            continue;
        };
        let variants_set: BTreeSet<&String> = variants.iter().collect();
        let declared_set: BTreeSet<&String> = declared.iter().collect();
        for variant in variants_set.difference(&declared_set) {
            let mut violation = Violation::error(
                missing_kind,
                format!(
                    "{what} variant `{variant}` exists on the enum but is not in `{name}::declaration()`; declare it (and give it a scenario)"
                ),
            )
            .aggregate(name);
            if what == "command" {
                violation = violation.command(variant);
                let events = aggregate
                    .events
                    .iter()
                    .map(|event| format!("\"{}\"", event.name))
                    .collect::<Vec<_>>()
                    .join(", ");
                let errors = aggregate
                    .errors
                    .iter()
                    .map(|error| format!("\"{}\"", error.code))
                    .collect::<Vec<_>>()
                    .join(", ");
                let emits = if events.is_empty() {
                    "/* event variant names this command may emit */".to_owned()
                } else {
                    events
                };
                let error_list = if errors.is_empty() {
                    "/* error codes this command may return */".to_owned()
                } else {
                    errors
                };
                violation.stub = Some(format!(
                    ".command(CommandDecl::new(\"{variant}\").doc(\"\").emits([{emits}]).errors([{error_list}]))"
                ));
            } else {
                violation.stub = Some(format!(".event(EventDecl::new(\"{variant}\"))"));
            }
            violations.push(violation);
        }
        for entry in declared_set.difference(&variants_set) {
            let mut violation = Violation::error(
                ViolationKind::DeclaredWithoutVariant,
                format!(
                    "`{name}::declaration()` declares {what} `{entry}` but the enum has no such variant (serde wire names count: `#[serde(rename)]`)"
                ),
            )
            .aggregate(name);
            if what == "command" {
                violation = violation.command(entry);
            }
            violations.push(violation);
        }
    }
}

fn check_naming(aggregate: &AggregateModel, violations: &mut Vec<Violation>) {
    let name = aggregate.name.as_str();
    let pascal_names = std::iter::once(("aggregate", name))
        .chain(
            aggregate
                .commands
                .iter()
                .map(|c| ("command", c.name.as_str())),
        )
        .chain(aggregate.events.iter().map(|e| ("event", e.name.as_str())));
    for (what, candidate) in pascal_names {
        if !is_pascal_case(candidate) {
            let mut violation = Violation::error(
                ViolationKind::InvalidName,
                format!(
                    "{what} name `{candidate}` must be PascalCase (ASCII letters and digits, e.g. `WasReset`); \
                     names are join keys (`Aggregate.Command`)"
                ),
            )
            .aggregate(name);
            if what == "command" {
                violation = violation.command(candidate);
            }
            violations.push(violation);
        }
    }
    for (what, names) in [
        (
            "command",
            aggregate
                .commands
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
        ),
        (
            "event",
            aggregate
                .events
                .iter()
                .map(|e| e.name.as_str())
                .collect::<Vec<_>>(),
        ),
    ] {
        let mut seen = BTreeSet::new();
        for declared in names {
            if !seen.insert(declared) {
                let mut violation = Violation::error(
                    ViolationKind::DuplicateDeclaration,
                    format!(
                        "{what} `{declared}` is declared more than once in `{name}::declaration()`"
                    ),
                )
                .aggregate(name);
                if what == "command" {
                    violation = violation.command(declared);
                }
                violations.push(violation);
            }
        }
    }
    for error in &aggregate.errors {
        if error.code.starts_with("triad.") {
            violations.push(
                Violation::error(
                    ViolationKind::ReservedErrorCode,
                    format!(
                        "error code `{}` uses the reserved `triad.` namespace (framework errors)",
                        error.code
                    ),
                )
                .aggregate(name),
            );
        }
    }
    for scenario in aggregate
        .scenarios
        .iter()
        .filter(|s| is_todo_stub_name(&s.name))
    {
        violations.push(
            Violation::error(
                ViolationKind::TodoScenarioName,
                format!(
                    "scenario `{}` still has a TODO name; rename it once it is filled in",
                    scenario.name
                ),
            )
            .aggregate(name)
            .scenario(&scenario.name, &scenario.source),
        );
    }
    for error in &aggregate.errors {
        if !is_valid_error_code(&error.code) {
            violations.push(
                Violation::error(
                    ViolationKind::InvalidErrorCode,
                    format!(
                        "error code `{}` must match ^[a-z][a-z0-9_]*\\.[a-z][a-z0-9_]*$ (e.g. `account.not_open`)",
                        error.code
                    ),
                )
                .aggregate(name),
            );
        }
    }
    let mut seen = BTreeSet::new();
    for scenario in &aggregate.scenarios {
        if !seen.insert(scenario.name.as_str()) {
            violations.push(
                Violation::error(
                    ViolationKind::DuplicateScenarioName,
                    format!(
                        "scenario name `{}` is used more than once in `{name}`",
                        scenario.name
                    ),
                )
                .aggregate(name)
                .scenario(&scenario.name, &scenario.source),
            );
        }
    }
}

fn is_todo_stub_name(name: &str) -> bool {
    let rest = name.trim_start();
    rest == "TODO" || rest.starts_with("TODO ") || rest.starts_with("TODO:")
}

fn check_projections(catalog: &Catalog, violations: &mut Vec<Violation>) {
    let mut seen = BTreeSet::new();
    for projection in &catalog.projections {
        if !seen.insert(projection.name.as_str()) {
            violations.push(
                Violation::error(
                    ViolationKind::RegistrationError,
                    format!("projection `{}` is registered twice", projection.name),
                )
                .aggregate(&projection.name),
            );
        }
        if projection.scenarios.is_empty() {
            violations.push(
                Violation::error(
                    ViolationKind::ProjectionWithoutScenario,
                    format!(
                        "projection `{}` has no scenario; add one to `Projection::scenarios()`",
                        projection.name
                    ),
                )
                .aggregate(&projection.name),
            );
        }
        for scenario in &projection.scenarios {
            if is_todo_stub_name(&scenario.name) {
                violations.push(
                    Violation::error(
                        ViolationKind::TodoScenarioName,
                        format!(
                            "scenario `{}` still has a TODO name; rename it once it is filled in",
                            scenario.name
                        ),
                    )
                    .aggregate(&projection.name)
                    .scenario(&scenario.name, &scenario.source),
                );
            }
        }
        let seen_events: BTreeSet<&str> = projection
            .scenarios
            .iter()
            .flat_map(|scenario| scenario.given.iter())
            .filter_map(|event| event.as_object())
            .filter_map(|object| object.keys().next().map(String::as_str))
            .collect();
        for read in &projection.reads {
            let event = read
                .rsplit_once('.')
                .map(|(_, event)| event)
                .unwrap_or(read);
            if !seen_events.contains(event) {
                violations.push(
                    Violation::warning(
                        ViolationKind::ProjectionEventNeverSeen,
                        format!(
                            "projection `{}` reads `{read}`, but no scenario gives that event",
                            projection.name
                        ),
                    )
                    .aggregate(&projection.name),
                );
            }
        }
    }
}

fn check_queries(catalog: &Catalog, violations: &mut Vec<Violation>) {
    let mut seen = BTreeSet::new();
    for query in &catalog.queries {
        if !seen.insert(query.name.as_str()) {
            violations.push(Violation::error(
                ViolationKind::DuplicateQuery,
                format!("query `{}` is declared twice", query.name),
            ));
        }
        if query.projection.is_empty()
            || !catalog
                .projections
                .iter()
                .any(|projection| projection.name == query.projection)
        {
            violations.push(Violation::error(
                ViolationKind::QueryNotExecutable,
                format!(
                    "query `{}` reads `{}`, which is not a registered projection",
                    query.name,
                    if query.projection.is_empty() {
                        "(none)"
                    } else {
                        query.projection.as_str()
                    }
                ),
            ));
        }
        if query.scenarios.is_empty() {
            violations.push(Violation::error(
                ViolationKind::QueryWithoutScenario,
                format!(
                    "query `{}` has no scenario; add one with `QueryDecl::scenario`",
                    query.name
                ),
            ));
        }
        for scenario in &query.scenarios {
            if is_todo_stub_name(&scenario.name) {
                violations.push(
                    Violation::error(
                        ViolationKind::TodoScenarioName,
                        format!(
                            "scenario `{}` still has a TODO name; rename it once it is filled in",
                            scenario.name
                        ),
                    )
                    .scenario(&scenario.name, &scenario.source),
                );
            }
        }
        for param in &query.params {
            let Some(aggregate) = &param.id_of else {
                continue;
            };
            if catalog.aggregate(aggregate).is_none() {
                violations.push(Violation::error(
                    ViolationKind::DanglingReference,
                    format!(
                        "query `{}` parameter `{}` takes ids of `{aggregate}`, which is not a registered aggregate",
                        query.name, param.name
                    ),
                ));
            }
        }
        for placeholder in crate::query::path_params(&query.route) {
            if !query.params.iter().any(|param| param.name == placeholder) {
                violations.push(Violation::error(
                    ViolationKind::QueryNotExecutable,
                    format!(
                        "query `{}` route `{}` has `{{{placeholder}}}` but no parameter of that name",
                        query.name, query.route
                    ),
                ));
            }
        }
    }
}

fn check_block_http(catalog: &Catalog, violations: &mut Vec<Violation>) {
    for aggregate in &catalog.aggregates {
        for command in &aggregate.commands {
            if command.route.is_none() {
                continue;
            }
            let mut required = BTreeSet::from([200u16]);
            for code in &command.errors {
                let status = aggregate
                    .errors
                    .iter()
                    .find(|error| &error.code == code)
                    .and_then(|error| error.http)
                    .unwrap_or(422);
                required.insert(status);
            }
            let phrases = command_phrases(aggregate, &command.name);
            for status in required {
                let needle = format!("response status is {status}");
                if !phrases
                    .iter()
                    .any(|phrase| crate::blocks::response_status(phrase) == Some(status))
                {
                    violations.push(
                        Violation::error(
                            ViolationKind::StatusUncovered,
                            format!(
                                "{}.{}: no scenario checks `{needle}`",
                                aggregate.name, command.name
                            ),
                        )
                        .aggregate(&aggregate.name)
                        .command(&command.name),
                    );
                }
            }
        }
    }
    for query in &catalog.queries {
        if !query.http_phrases {
            continue;
        }
        let mut required = BTreeSet::from([200u16]);
        if query.by_key {
            required.insert(404);
        }
        if query.authorized {
            required.insert(401);
        }
        let phrases: Vec<&str> = query
            .scenarios
            .iter()
            .flat_map(|scenario| scenario.phrases.iter().map(String::as_str))
            .collect();
        for status in required {
            let needle = format!("response status is {status}");
            if !phrases
                .iter()
                .any(|phrase| crate::blocks::response_status(phrase) == Some(status))
            {
                violations.push(Violation::error(
                    ViolationKind::StatusUncovered,
                    format!("query `{}`: no scenario checks `{needle}`", query.name),
                ));
            }
        }
    }
    for process in &catalog.processes {
        if process.scenarios.is_empty() {
            violations.push(Violation::error(
                ViolationKind::ProcessWithoutScenario,
                format!("process `{}` has no behavior", process.name),
            ));
        }
    }
}

fn command_phrases(aggregate: &AggregateModel, command: &str) -> Vec<String> {
    let mut phrases = Vec::new();
    for scenario in &aggregate.scenarios {
        let touches = scenario
            .steps
            .iter()
            .any(|step| step.command.as_deref() == Some(command));
        if !touches {
            continue;
        }
        for step in &scenario.steps {
            collect_phrases(&serde_json::Value::Array(step.then.clone()), &mut phrases);
        }
    }
    phrases
}

fn collect_phrases(value: &serde_json::Value, out: &mut Vec<String>) {
    match value {
        serde_json::Value::Array(items) => {
            for item in items {
                collect_phrases(item, out);
            }
        }
        serde_json::Value::Object(map) => {
            if let Some(serde_json::Value::Array(list)) = map.get("phrases") {
                for item in list {
                    if let Some(text) = item.as_str() {
                        out.push(text.to_owned());
                    }
                }
            }
        }
        _ => {}
    }
}

fn check_uncovered(aggregate: &AggregateModel, violations: &mut Vec<Violation>) {
    let command_type = aggregate
        .rust_types
        .command
        .rsplit_once("::")
        .map_or(aggregate.rust_types.command.as_str(), |(_, ty)| ty)
        .to_owned();
    for command in aggregate.commands.iter().filter(|c| c.scenarios.is_empty()) {
        let entry = format!("{}.{}", aggregate.name, command.name);
        let mut violation = Violation::error(
            ViolationKind::CommandWithoutScenario,
            format!(
                "command `{entry}` has no scenario; add one to `Spec::scenarios()` for `{}` (stub attached)",
                aggregate.name
            ),
        )
        .aggregate(&aggregate.name)
        .command(&command.name);
        let shape = aggregate
            .schemas
            .as_ref()
            .and_then(|schemas| variant_shape(&schemas.command, &command.name));
        let payload = match shape {
            Some(VariantShape::Unit) => String::new(),
            Some(VariantShape::Tuple) => {
                "(/* payload: see `describe --aggregate` schemas.command */)".to_owned()
            }
            _ => aggregate
                .schemas
                .as_ref()
                .and_then(|schemas| command_struct_fields(&schemas.command, &command.name))
                .map(|fields| {
                    let body = fields
                        .iter()
                        .map(|(name, hint)| format!("{name}: /* {hint} */"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!(" {{ {body} }}")
                })
                .unwrap_or_else(|| {
                    " { /* fields: see `describe --aggregate` schemas.command */ }".to_owned()
                }),
        };
        violation.stub = Some(format!(
            "Self::scenario(\"TODO {cmd}: describe the behaviour\")\n    .given([/* events */])\n    .when({ty}::{cmd}{payload})\n    .then_events([/* events */])",
            cmd = command.name,
            ty = command_type,
        ));
        violations.push(violation);
    }
}

fn check_duplicate_error_codes(catalog: &Catalog, violations: &mut Vec<Violation>) {
    let mut owners: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for aggregate in &catalog.aggregates {
        for error in &aggregate.errors {
            owners
                .entry(error.code.as_str())
                .or_default()
                .push(aggregate.name.as_str());
        }
    }
    for (code, aggregates) in owners.into_iter().filter(|(_, a)| a.len() > 1) {
        violations.push(
            Violation::error(
                ViolationKind::DuplicateErrorCode,
                format!(
                    "error code `{code}` is declared more than once ({}); codes are unique per application",
                    aggregates.join(", ")
                ),
            )
            .aggregate(aggregates[0]),
        );
    }
}

fn measure(results: &[ScenarioResult]) -> MeasuredCoverage {
    let mut executed = BTreeSet::new();
    let mut emitted = BTreeSet::new();
    let mut observed = BTreeSet::new();
    let mut command_errors = BTreeSet::new();
    let mut command_emits = BTreeSet::new();
    for result in results {
        for pair in &result.command_errors {
            command_errors.insert(format!("{}.{pair}", result.aggregate));
        }
        for pair in &result.command_emits {
            command_emits.insert(format!("{}.{pair}", result.aggregate));
        }
        for command in &result.commands {
            executed.insert(format!("{}.{command}", result.aggregate));
        }
        for event in &result.emitted_events {
            emitted.insert(format!("{}.{event}", result.aggregate));
        }
        for code in &result.errors_observed {
            observed.insert(format!("{}/{code}", result.aggregate));
        }
    }
    MeasuredCoverage {
        commands_executed: executed.into_iter().collect(),
        events_emitted: emitted.into_iter().collect(),
        errors_observed: observed.into_iter().collect(),
        command_errors_observed: command_errors.into_iter().collect(),
        command_emits_observed: command_emits.into_iter().collect(),
    }
}

fn check_unexercised(
    catalog: &Catalog,
    measured: &MeasuredCoverage,
    violations: &mut Vec<Violation>,
) {
    for aggregate in &catalog.aggregates {
        for error in &aggregate.errors {
            let key = format!("{}/{}", aggregate.name, error.code);
            if !measured.errors_observed.contains(&key) {
                violations.push(
                    Violation::warning(
                        ViolationKind::ErrorNeverExercised,
                        format!(
                            "error `{}` is declared but no scenario triggers it",
                            error.code
                        ),
                    )
                    .aggregate(&aggregate.name),
                );
            }
        }
        for command in &aggregate.commands {
            for code in &command.errors {
                let anywhere = measured
                    .errors_observed
                    .contains(&format!("{}/{code}", aggregate.name));
                let here = measured
                    .command_errors_observed
                    .contains(&format!("{}.{}/{code}", aggregate.name, command.name));
                if anywhere && !here {
                    violations.push(
                        Violation::warning(
                            ViolationKind::CommandErrorNeverExercised,
                            format!(
                                "command `{}` declares error `{code}` but no scenario of that command triggers it",
                                command.name
                            ),
                        )
                        .aggregate(&aggregate.name)
                        .command(&command.name),
                    );
                }
            }
            for event in &command.emits {
                let anywhere = measured
                    .events_emitted
                    .contains(&format!("{}.{event}", aggregate.name));
                let here = measured
                    .command_emits_observed
                    .contains(&format!("{}.{}>{event}", aggregate.name, command.name));
                if anywhere && !here {
                    violations.push(
                        Violation::warning(
                            ViolationKind::CommandEmitNeverObserved,
                            format!(
                                "command `{}` declares event `{event}` but no scenario of that command emits it",
                                command.name
                            ),
                        )
                        .aggregate(&aggregate.name)
                        .command(&command.name),
                    );
                }
            }
        }
        for event in &aggregate.events {
            let key = format!("{}.{}", aggregate.name, event.name);
            if !measured.events_emitted.contains(&key) {
                violations.push(
                    Violation::warning(
                        ViolationKind::EventNeverEmitted,
                        format!(
                            "event `{}` is declared but no scenario emits it",
                            event.name
                        ),
                    )
                    .aggregate(&aggregate.name),
                );
            }
        }
    }
}

/// One-line test helper: `#[test] fn spec() { triad_core::assert_passes(&app()) }`.
///
/// **Strict**: warnings (unedited `TODO` scenarios are errors anyway; unexercised errors, events
/// that no command-level scenario produces, error-count mismatches) fail the test too, so the
/// agent's main loop sees them. Use [`assert_passes_with`] with [`CheckOptions::lenient`] to opt out.
///
/// # Panics
/// Panics with the failing violations and each failing scenario's JSON context.
pub fn assert_passes(app: &App) {
    assert_passes_with(app, CheckOptions::strict());
}

/// Like [`assert_passes`] with explicit options.
///
/// # Panics
/// Panics with the failing violations and each failing scenario's JSON context.
pub fn assert_passes_with(app: &App, options: CheckOptions) {
    let report = check(app, options);
    if report.passed {
        return;
    }
    let failing: Vec<_> = report
        .results
        .iter()
        .filter_map(|r| r.context.as_ref())
        .collect();
    let errors: Vec<_> = report
        .violations
        .iter()
        .filter(|v| {
            v.severity == Severity::Error || (options.strict && v.severity == Severity::Warning)
        })
        .collect();
    let payload = serde_json::json!({ "violations": errors, "failing_scenarios": failing });
    panic!(
        "triad check failed:\n{}",
        serde_json::to_string_pretty(&payload).unwrap_or_default()
    );
}
