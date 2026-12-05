//! Declared queries: a pure function from a projection's rows and parameters to a result.
//!
//! A query does no IO. `check` folds the scenario's events through the projection and runs the
//! query in memory. `triad-http` loads the stored rows (or folds the log, for an on-request
//! projection) and calls the same function.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, Location, catch_unwind};
use std::sync::Arc;

use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::projection::{GivenEvent, Projection, RecordedEvent, fold_projection, record_given};
use crate::scenario::ScenarioResult;
use crate::schema::schema_for;

/// Why a query did not return a result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QueryError {
    /// No row matched the parameters.
    NotFound,
    /// The parameters or the rows were rejected.
    Message(String),
}

impl std::fmt::Display for QueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => f.write_str("not found"),
            Self::Message(message) => f.write_str(message),
        }
    }
}

/// One parameter of a query. A `{name}` placeholder in the route is taken from the path;
/// every other parameter is a query-string field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryParam {
    /// Name, also the placeholder and the query-string key.
    pub name: &'static str,
    /// Explanation.
    pub doc: &'static str,
    /// The HTTP route rejects a call that omits this parameter.
    pub required: bool,
}

type FoldFn =
    Arc<dyn Fn(&[RecordedEvent]) -> Result<BTreeMap<String, Value>, String> + Send + Sync>;
type SelectFn = Arc<
    dyn Fn(&BTreeMap<String, Value>, &Map<String, Value>) -> Result<Value, QueryError>
        + Send
        + Sync,
>;

/// A query declaration: the name, the projection it reads, the parameters, and the function.
///
/// Register it with [`Declaration::query`](crate::Declaration::query) or
/// [`App::query`](crate::App::query).
pub struct QueryDecl {
    name: &'static str,
    doc: &'static str,
    projection: &'static str,
    params: Vec<QueryParam>,
    route: String,
    result_schema: Value,
    scenarios: Vec<QueryScenario>,
    fold: FoldFn,
    select: SelectFn,
    has_select: bool,
    /// Parameter whose value is the row key. `None` reads every row.
    by_key: Option<&'static str>,
    /// When set, a page can subscribe and be pushed a new answer.
    live: bool,
}

impl Clone for QueryDecl {
    fn clone(&self) -> Self {
        Self {
            name: self.name,
            doc: self.doc,
            projection: self.projection,
            params: self.params.clone(),
            route: self.route.clone(),
            result_schema: self.result_schema.clone(),
            scenarios: self.scenarios.clone(),
            fold: Arc::clone(&self.fold),
            select: Arc::clone(&self.select),
            has_select: self.has_select,
            by_key: self.by_key,
            live: self.live,
        }
    }
}

impl std::fmt::Debug for QueryDecl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QueryDecl")
            .field("name", &self.name)
            .field("projection", &self.projection)
            .field("route", &self.route)
            .finish()
    }
}

impl QueryDecl {
    /// A query with this catalog name. The default route is `GET /queries/{kebab-name}`.
    pub fn new(name: &'static str) -> Self {
        Self {
            name,
            doc: "",
            projection: "",
            params: Vec::new(),
            route: format!("/queries/{}", kebab(name)),
            result_schema: Value::Null,
            scenarios: Vec::new(),
            fold: Arc::new(|_| Ok(BTreeMap::new())),
            select: Arc::new(|_, _| {
                Err(QueryError::Message(
                    "query has no select function".to_owned(),
                ))
            }),
            has_select: false,
            by_key: None,
            live: false,
        }
    }

    /// Marks the query live: a page can subscribe and be sent a new answer when the rows change.
    ///
    /// The subscription is a wake-up, not a row. The page re-runs the query, so a missed wake
    /// still leaves the next answer current.
    #[must_use]
    pub fn live(mut self) -> Self {
        self.live = true;
        self
    }

    /// The parameter that is the projection row key.
    ///
    /// A stored projection is then read with one keyed lookup instead of loading every row.
    #[must_use]
    pub fn by_key(mut self, param: &'static str) -> Self {
        self.by_key = Some(param);
        self
    }

    /// Sets the explanation.
    #[must_use]
    pub fn doc(mut self, doc: &'static str) -> Self {
        self.doc = doc;
        self
    }

    /// Names the projection whose rows this query reads, and folds scenarios with that type.
    #[must_use]
    pub fn reads<P: Projection>(mut self) -> Self {
        self.projection = P::NAME;
        self.fold = Arc::new(|events| {
            fold_projection::<P>(events).map(|rows| {
                rows.into_iter()
                    .filter_map(|(key, row)| {
                        serde_json::to_value(row).ok().map(|value| (key, value))
                    })
                    .collect()
            })
        });
        self
    }

    /// Adds a required parameter.
    #[must_use]
    pub fn param(mut self, name: &'static str) -> Self {
        self.params.push(QueryParam {
            name,
            doc: "",
            required: true,
        });
        self
    }

    /// Sets the HTTP path. `{name}` placeholders are path parameters; other parameters are
    /// query-string fields. Example: `"/accounts/{id}/balance"`.
    #[must_use]
    pub fn route(mut self, route: impl Into<String>) -> Self {
        self.route = route.into();
        self
    }

    /// The function. `rows` is every row of the projection, keyed the way [`Projection::key`]
    /// keys them. `Out` is the JSON result.
    #[must_use]
    pub fn select<P, Out, F>(mut self, select: F) -> Self
    where
        P: Projection,
        Out: Serialize + JsonSchema,
        F: Fn(&BTreeMap<String, P>, &Map<String, Value>) -> Result<Out, QueryError>
            + Send
            + Sync
            + 'static,
    {
        if self.projection != P::NAME {
            self = self.reads::<P>();
        }
        self.result_schema = schema_for::<Out>();
        self.has_select = true;
        self.select = Arc::new(move |rows, params| {
            let mut typed = BTreeMap::new();
            for (key, value) in rows {
                let row = serde_json::from_value(value.clone())
                    .map_err(|err| QueryError::Message(err.to_string()))?;
                typed.insert(key.clone(), row);
            }
            let output = select(&typed, params)?;
            serde_json::to_value(output).map_err(|err| QueryError::Message(err.to_string()))
        });
        self
    }

    /// Adds a scenario. The gate fails a query that has none.
    #[must_use]
    pub fn scenario(mut self, scenario: QueryScenario) -> Self {
        self.scenarios.push(scenario);
        self
    }

    /// Catalog name.
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Explanation.
    pub fn doc_text(&self) -> &'static str {
        self.doc
    }

    /// Projection name. Empty until [`reads`](Self::reads) or [`select`](Self::select).
    pub fn projection(&self) -> &'static str {
        self.projection
    }

    /// Parameters.
    pub fn params(&self) -> &[QueryParam] {
        &self.params
    }

    /// HTTP path.
    pub fn http_route(&self) -> &str {
        &self.route
    }

    /// JSON Schema of the result. Null until [`select`](Self::select).
    pub fn result_schema(&self) -> &Value {
        &self.result_schema
    }

    /// Scenarios.
    pub fn scenarios(&self) -> &[QueryScenario] {
        &self.scenarios
    }

    /// `true` when [`select`](Self::select) was called.
    pub fn has_select(&self) -> bool {
        self.has_select
    }

    /// The row-key parameter, when [`by_key`](Self::by_key) was set.
    pub fn by_key_name(&self) -> Option<&'static str> {
        self.by_key
    }

    /// `true` after [`live`](Self::live).
    pub fn is_live(&self) -> bool {
        self.live
    }

    /// Folds events into rows with the projection this query reads.
    ///
    /// # Errors
    ///
    /// The projection's `apply` failed.
    pub fn fold(&self, events: &[RecordedEvent]) -> Result<BTreeMap<String, Value>, String> {
        (self.fold)(events)
    }

    /// Runs the query against rows that are already folded.
    ///
    /// # Errors
    ///
    /// [`QueryError::NotFound`] or a message from the select function.
    pub fn select_rows(
        &self,
        rows: &BTreeMap<String, Value>,
        params: &Map<String, Value>,
    ) -> Result<Value, QueryError> {
        (self.select)(rows, params)
    }

    pub(crate) fn run_scenarios(&self, runner: &str) -> Vec<ScenarioResult> {
        self.scenarios
            .iter()
            .map(|scenario| scenario.run(self, runner))
            .collect()
    }

    pub(crate) fn model(&self) -> QueryModel {
        QueryModel {
            name: self.name.to_owned(),
            doc: self.doc.to_owned(),
            projection: self.projection.to_owned(),
            route: self.route.clone(),
            params: self
                .params
                .iter()
                .map(|param| QueryParamModel {
                    name: param.name.to_owned(),
                    doc: param.doc.to_owned(),
                    required: param.required,
                })
                .collect(),
            result_schema: self.result_schema.clone(),
            scenarios: self
                .scenarios
                .iter()
                .map(|scenario| QueryScenarioModel {
                    name: scenario.name.clone(),
                    source: format!("{}:{}", scenario.source.file(), scenario.source.line()),
                    given: scenario
                        .events
                        .iter()
                        .map(|event| event.payload.clone())
                        .collect(),
                    params: scenario.params.clone(),
                })
                .collect(),
            live: self.live,
        }
    }
}

/// A query in the catalog.
#[derive(Clone, Debug, PartialEq, Serialize, serde::Deserialize)]
pub struct QueryModel {
    /// Name.
    pub name: String,
    /// Explanation.
    pub doc: String,
    /// Projection it reads.
    pub projection: String,
    /// HTTP path.
    pub route: String,
    /// Parameters.
    pub params: Vec<QueryParamModel>,
    /// JSON Schema of the result.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub result_schema: Value,
    /// Scenarios.
    pub scenarios: Vec<QueryScenarioModel>,
    /// [`QueryDecl::live`] was set. Absent in a catalog written before live queries means false.
    #[serde(default)]
    pub live: bool,
}

/// A query parameter in the catalog.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct QueryParamModel {
    /// Name.
    pub name: String,
    /// Explanation.
    pub doc: String,
    /// Required.
    pub required: bool,
}

/// A query scenario as data.
#[derive(Clone, Debug, PartialEq, Serialize, serde::Deserialize)]
pub struct QueryScenarioModel {
    /// Name.
    pub name: String,
    /// `file:line`.
    pub source: String,
    /// Given events.
    pub given: Vec<Value>,
    /// Parameters.
    pub params: Value,
}

/// Given these events, the query returns this. Built with [`QueryDecl::scenario`].
pub struct QueryScenario {
    name: String,
    source: &'static Location<'static>,
    events: Vec<GivenEvent>,
    params: Value,
    expect: QueryExpect,
    build_errors: Vec<String>,
}

impl Clone for QueryScenario {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            source: self.source,
            events: self.events.clone(),
            params: self.params.clone(),
            expect: self.expect.clone(),
            build_errors: self.build_errors.clone(),
        }
    }
}

#[derive(Clone, Debug)]
enum QueryExpect {
    Value(Value),
    NotFound,
}

impl QueryScenario {
    /// Starts a scenario and records the caller's `file:line`.
    #[track_caller]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            source: Location::caller(),
            events: Vec::new(),
            params: Value::Object(Map::new()),
            expect: QueryExpect::Value(Value::Null),
            build_errors: Vec::new(),
        }
    }

    /// Appends one event, the same shape as [`crate::ProjectionScenario::given`].
    #[must_use]
    pub fn given(
        mut self,
        aggregate: impl Into<String>,
        stream_id: impl Into<String>,
        event: impl Serialize,
    ) -> Self {
        match serde_json::to_value(&event) {
            Ok(payload) => self.events.push(GivenEvent {
                aggregate: aggregate.into(),
                stream_id: stream_id.into(),
                payload,
                schema_version: 1,
            }),
            Err(error) => self
                .build_errors
                .push(format!("could not serialize a given event: {error}")),
        }
        self
    }

    /// Parameters, as a JSON object (`{"id": "acc-1"}`).
    #[must_use]
    pub fn params(mut self, params: impl Serialize) -> Self {
        match serde_json::to_value(&params) {
            Ok(value) => self.params = value,
            Err(error) => self
                .build_errors
                .push(format!("could not serialize query parameters: {error}")),
        }
        self
    }

    /// The JSON the query returns.
    #[must_use]
    pub fn expect(mut self, output: impl Serialize) -> Self {
        match serde_json::to_value(&output) {
            Ok(value) => self.expect = QueryExpect::Value(value),
            Err(error) => self
                .build_errors
                .push(format!("could not serialize the expected result: {error}")),
        }
        self
    }

    /// The query returns [`QueryError::NotFound`].
    #[must_use]
    pub fn expect_not_found(mut self) -> Self {
        self.expect = QueryExpect::NotFound;
        self
    }

    fn run(&self, query: &QueryDecl, _runner: &str) -> ScenarioResult {
        let mut failures = self.build_errors.clone();
        if failures.is_empty() {
            let recorded = record_given(&self.events);
            match query.fold(&recorded) {
                Err(error) => failures.push(error),
                Ok(rows) => {
                    let params = self.params.as_object().cloned().unwrap_or_default();
                    match catch_unwind(AssertUnwindSafe(|| query.select_rows(&rows, &params))) {
                        Err(payload) => failures.push(format!(
                            "query panicked: {}",
                            payload
                                .downcast_ref::<&str>()
                                .copied()
                                .unwrap_or("non-string panic")
                        )),
                        Ok(Ok(value)) => {
                            if let QueryExpect::Value(expected) = &self.expect {
                                if value != *expected {
                                    failures.push(format!(
                                        "query returned {}",
                                        serde_json::to_string(&value)
                                            .unwrap_or_else(|_| "?".into())
                                    ));
                                }
                            } else {
                                failures.push(
                                    "expected not found, but the query returned a result".into(),
                                );
                            }
                        }
                        Ok(Err(QueryError::NotFound)) => {
                            if !matches!(self.expect, QueryExpect::NotFound) {
                                failures.push("query returned not found".into());
                            }
                        }
                        Ok(Err(QueryError::Message(message))) => failures.push(message),
                    }
                }
            }
        }
        ScenarioResult {
            aggregate: query.name.to_owned(),
            scenario: self.name.clone(),
            source: format!("{}:{}", self.source.file(), self.source.line()),
            commands: Vec::new(),
            passed: failures.is_empty(),
            failures,
            emitted_events: Vec::new(),
            errors_observed: Vec::new(),
            command_errors: Vec::new(),
            command_emits: Vec::new(),
            failed_step: None,
            context: None,
        }
    }
}

/// `AccountBalance` becomes `account-balance`.
pub fn kebab(name: &str) -> String {
    let mut out = String::new();
    for (index, character) in name.chars().enumerate() {
        if character.is_uppercase() && index > 0 {
            out.push('-');
        }
        out.extend(character.to_lowercase());
    }
    out
}

/// Path placeholders in `route`, in order (`/accounts/{id}/balance` -> `["id"]`).
pub fn path_params(route: &str) -> Vec<&str> {
    let mut names = Vec::new();
    let mut rest = route;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        if let Some(end) = after.find('}') {
            names.push(&after[..end]);
            rest = &after[end + 1..];
        } else {
            break;
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projection::ProjectionScenario;
    use serde::Deserialize;
    use serde_json::json;

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    struct Row {
        n: i64,
    }

    impl Projection for Row {
        const NAME: &'static str = "Row";
        fn reads() -> &'static [&'static str] {
            &["Item.Added"]
        }
        fn key(record: &RecordedEvent) -> Option<String> {
            Some(record.stream_id.clone())
        }
        fn apply(row: Option<Self>, _record: &RecordedEvent) -> Result<Option<Self>, String> {
            let mut row = row.unwrap_or(Self { n: 0 });
            row.n += 1;
            Ok(Some(row))
        }
        fn scenarios() -> Vec<ProjectionScenario<Self>> {
            Vec::new()
        }
    }

    #[test]
    fn a_query_scenario_folds_then_selects() {
        let query = QueryDecl::new("Count")
            .reads::<Row>()
            .param("id")
            .select(
                |rows: &BTreeMap<String, Row>, params: &Map<String, Value>| {
                    let id = params.get("id").and_then(Value::as_str).unwrap_or("");
                    rows.get(id).cloned().ok_or(QueryError::NotFound)
                },
            )
            .scenario(
                QueryScenario::new("one")
                    .given("Item", "a", json!({ "Added": {} }))
                    .params(json!({ "id": "a" }))
                    .expect(json!({ "n": 1 })),
            );
        let results = query.run_scenarios("cargo test");
        assert!(results[0].passed, "{:?}", results[0].failures);
        assert!(!query.is_live());
        let model = query.model();
        assert!(!model.live);
        let live = query.live();
        assert!(live.is_live());
        assert!(live.model().live);
    }
}
