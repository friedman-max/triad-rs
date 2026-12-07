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
use serde::de::DeserializeOwned;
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
///
/// The value always reaches the select function as a JSON string, whatever its type. The type
/// is for the catalog, OpenAPI and the dev dashboard's input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryParam {
    /// Name, also the placeholder and the query-string key.
    pub name: &'static str,
    /// Explanation.
    pub doc: &'static str,
    /// The HTTP route rejects a call that omits this parameter.
    pub required: bool,
    /// JSON Schema of the value, from [`QueryDecl::param_type`]. `Null` means untyped text.
    pub schema: Value,
    /// The aggregate whose stream ids this parameter takes, from [`QueryDecl::param_id_of`].
    pub id_of: Option<&'static str>,
}

impl QueryParam {
    fn new(name: &'static str, required: bool) -> Self {
        Self {
            name,
            doc: "",
            required,
            schema: Value::Null,
            id_of: None,
        }
    }
}

type FoldFn =
    Arc<dyn Fn(&[RecordedEvent]) -> Result<BTreeMap<String, Value>, String> + Send + Sync>;
type SelectFn = Arc<
    dyn Fn(&BTreeMap<String, Value>, &Map<String, Value>) -> Result<Value, QueryError>
        + Send
        + Sync,
>;

/// Request headers as a query block's `authorize` sees them. Names are compared
/// case-insensitively.
#[derive(Clone, Debug, Default)]
pub struct HeaderView {
    pairs: Vec<(String, String)>,
}

impl HeaderView {
    /// Headers from `(name, value)` pairs.
    pub fn new(pairs: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>) -> Self {
        Self {
            pairs: pairs
                .into_iter()
                .map(|(name, value)| (name.into(), value.into()))
                .collect(),
        }
    }

    /// The first value of `name`, ignoring ASCII case.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.pairs
            .iter()
            .find(|(candidate, _)| candidate.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// `authorize` or `scope` refused the request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthFailure {
    /// HTTP status.
    pub status: u16,
    /// What the caller should see.
    pub detail: String,
}

type AuthHook = Arc<dyn Fn(&HeaderView) -> Result<(), AuthFailure> + Send + Sync>;
type ScopeHook =
    Arc<dyn Fn(&HeaderView, &mut Map<String, Value>) -> Result<(), AuthFailure> + Send + Sync>;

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
    /// Block queries ask the gate for `response status is …` phrases.
    http_phrases: bool,
    authorize: Option<AuthHook>,
    scope: Option<ScopeHook>,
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
            http_phrases: self.http_phrases,
            authorize: self.authorize.clone(),
            scope: self.scope.clone(),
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
            http_phrases: false,
            authorize: None,
            scope: None,
        }
    }

    /// The gate requires a scenario phrase for each HTTP status this query can return.
    #[must_use]
    pub fn http_phrases(mut self) -> Self {
        self.http_phrases = true;
        self
    }

    /// Rejects a request before the query runs. The HTTP adapter maps [`AuthFailure`] to
    /// problem+json.
    #[must_use]
    pub fn authorize(mut self, authorize: AuthHook) -> Self {
        self.authorize = Some(authorize);
        self
    }

    /// Rewrites parameters after [`authorize`](Self::authorize).
    #[must_use]
    pub fn scope(mut self, scope: ScopeHook) -> Self {
        self.scope = Some(scope);
        self
    }

    /// The authorize hook, if the block set one.
    #[must_use]
    pub fn authorize_hook(&self) -> Option<&AuthHook> {
        self.authorize.as_ref()
    }

    /// The scope hook, if the block set one.
    #[must_use]
    pub fn scope_hook(&self) -> Option<&ScopeHook> {
        self.scope.as_ref()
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
        self.params.push(QueryParam::new(name, true));
        self
    }

    /// Adds an optional parameter: a filter, a sort or a page number the caller may leave out.
    /// The select function sees it only when it was sent.
    #[must_use]
    pub fn optional_param(mut self, name: &'static str) -> Self {
        self.params.push(QueryParam::new(name, false));
        self
    }

    /// The parameter called `name`, added as required when it was not declared yet.
    fn param_mut(&mut self, name: &'static str) -> &mut QueryParam {
        let index = match self.params.iter().position(|param| param.name == name) {
            Some(index) => index,
            None => {
                self.params.push(QueryParam::new(name, true));
                self.params.len() - 1
            }
        };
        &mut self.params[index]
    }

    /// Explains a parameter in the catalog, OpenAPI and the dev dashboard.
    #[must_use]
    pub fn param_doc(mut self, name: &'static str, doc: &'static str) -> Self {
        self.param_mut(name).doc = doc;
        self
    }

    /// Gives a parameter a type: its JSON Schema goes into the catalog and OpenAPI, and the
    /// dev dashboard shows a matching input (a number box, a choice of enum values). The value
    /// still reaches the select function as a string.
    ///
    /// ```
    /// use triad_core::QueryDecl;
    /// let query = QueryDecl::new("Search").optional_param("page").param_type::<u32>("page");
    /// assert_eq!(query.params()[0].schema["type"], "integer");
    /// ```
    #[must_use]
    pub fn param_type<T: JsonSchema>(mut self, name: &'static str) -> Self {
        self.param_mut(name).schema = schema_for::<T>();
        self
    }

    /// Says a parameter takes a stream id of `aggregate`, so the dev dashboard offers a picker
    /// of that aggregate's streams. `check` refuses an aggregate the app does not register.
    #[must_use]
    pub fn param_id_of(mut self, name: &'static str, aggregate: &'static str) -> Self {
        self.param_mut(name).id_of = Some(aggregate);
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

    /// After the select function returns one row, drop it (as not found) when `allow` is false.
    ///
    /// Used to hide a row the caller does not own. `scope` should already have written the
    /// caller's id into `params`.
    #[must_use]
    pub fn keep_row<P, F>(mut self, allow: F) -> Self
    where
        P: DeserializeOwned + Send + Sync + 'static,
        F: Fn(&P, &Map<String, Value>) -> bool + Send + Sync + 'static,
    {
        let previous = Arc::clone(&self.select);
        self.select = Arc::new(move |rows, params| {
            let value = previous(rows, params)?;
            let typed: P = serde_json::from_value(value.clone())
                .map_err(|err| QueryError::Message(err.to_string()))?;
            if allow(&typed, params) {
                Ok(value)
            } else {
                Err(QueryError::NotFound)
            }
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
                    schema: param.schema.clone(),
                    id_of: param.id_of.map(str::to_owned),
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
                    phrases: scenario.phrases.clone(),
                })
                .collect(),
            live: self.live,
            http_phrases: self.http_phrases,
            by_key: self.by_key.is_some(),
            authorized: self.authorize.is_some(),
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
    /// The block asked for HTTP status phrases. Absent means a hand-written query.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub http_phrases: bool,
    /// [`.by_key`](QueryDecl::by_key) was set, so a missing row is 404.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_key: bool,
    /// [`.authorize`](QueryDecl::authorize) was set, so a refused caller is 401.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub authorized: bool,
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
    /// JSON Schema of the value. Absent (null) means untyped text.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub schema: Value,
    /// The aggregate whose stream ids this parameter takes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id_of: Option<String>,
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
    /// Behavior phrases (`response status is 200`, …). Empty for a hand-written scenario.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub phrases: Vec<String>,
}

/// Given these events, the query returns this. Built with [`QueryDecl::scenario`].
pub struct QueryScenario {
    name: String,
    source: &'static Location<'static>,
    events: Vec<GivenEvent>,
    params: Value,
    expect: QueryExpect,
    phrases: Vec<String>,
    headers: Vec<(String, String)>,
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
            phrases: self.phrases.clone(),
            headers: self.headers.clone(),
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
    /// Replaces the recorded `file:line`, for builders that start scenarios on the caller's
    /// behalf (blocks), so the catalog points at the app's code.
    #[must_use]
    pub(crate) fn at(mut self, source: &'static Location<'static>) -> Self {
        self.source = source;
        self
    }

    /// Starts a scenario and records the caller's `file:line`.
    #[track_caller]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            source: Location::caller(),
            events: Vec::new(),
            params: Value::Object(Map::new()),
            expect: QueryExpect::Value(Value::Null),
            phrases: Vec::new(),
            headers: Vec::new(),
            build_errors: Vec::new(),
        }
    }

    /// Phrases checked against the query result and its HTTP mapping.
    #[must_use]
    pub fn phrases(mut self, phrases: Vec<String>) -> Self {
        self.phrases = phrases;
        self
    }

    /// Headers the authorize hook sees for this scenario.
    #[must_use]
    pub fn headers(mut self, headers: Vec<(String, String)>) -> Self {
        self.headers = headers;
        self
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
        let refusal = expected_refusal(&self.phrases);
        if failures.is_empty() {
            if let Some(status) = refusal {
                let headers = HeaderView::new(self.headers.iter().cloned());
                let mut params = self.params.as_object().cloned().unwrap_or_default();
                match refuse(query, &headers, &mut params) {
                    None if query.authorize_hook().is_none() && query.scope_hook().is_none() => {
                        failures.push(format!(
                            "scenario expects {status} but the query has no authorize or scope hook"
                        ));
                    }
                    None => failures.push(format!(
                        "scenario expects {status} but authorize and scope allowed the request"
                    )),
                    Some(failure) => {
                        let code = if failure.status == 403 {
                            "triad.forbidden"
                        } else {
                            "triad.unauthorized"
                        };
                        let body = serde_json::json!({
                            "status": failure.status,
                            "code": code,
                            "detail": failure.detail,
                        });
                        failures.extend(crate::blocks::check_outcome(
                            &self.phrases,
                            &[],
                            &Value::Null,
                            None,
                            Some((failure.status, &body)),
                        ));
                    }
                }
            } else {
                let recorded = record_given(&self.events);
                match query.fold(&recorded) {
                    Err(error) => failures.push(error),
                    Ok(rows) => {
                        let mut params = self.params.as_object().cloned().unwrap_or_default();
                        let headers = HeaderView::new(self.headers.iter().cloned());
                        if let Some(failure) = refuse(query, &headers, &mut params) {
                            failures.push(format!(
                            "authorize or scope refused a scenario that expects the query to run: {}",
                            failure.detail
                        ));
                        }
                        if failures.is_empty() {
                            match catch_unwind(AssertUnwindSafe(|| {
                                query.select_rows(&rows, &params)
                            })) {
                                Err(payload) => failures.push(format!(
                                    "query panicked: {}",
                                    payload
                                        .downcast_ref::<&str>()
                                        .copied()
                                        .unwrap_or("non-string panic")
                                )),
                                Ok(Ok(value)) => {
                                    if let QueryExpect::Value(expected) = &self.expect {
                                        if expected != &Value::Null && value != *expected {
                                            failures.push(format!(
                                                "query returned {}",
                                                serde_json::to_string(&value)
                                                    .unwrap_or_else(|_| "?".into())
                                            ));
                                        }
                                    } else {
                                        failures.push(
                                            "expected not found, but the query returned a result"
                                                .into(),
                                        );
                                    }
                                    if !self.phrases.is_empty() && failures.is_empty() {
                                        failures.extend(crate::blocks::check_outcome(
                                            &self.phrases,
                                            &[],
                                            &Value::Null,
                                            None,
                                            Some((200, &value)),
                                        ));
                                    }
                                }
                                Ok(Err(QueryError::NotFound)) => {
                                    if !matches!(self.expect, QueryExpect::NotFound) {
                                        failures.push("query returned not found".into());
                                    }
                                    if !self.phrases.is_empty() {
                                        let body = serde_json::json!({
                                            "status": 404,
                                            "code": "triad.not_found",
                                            "detail": "not found",
                                        });
                                        failures.extend(crate::blocks::check_outcome(
                                            &self.phrases,
                                            &[],
                                            &Value::Null,
                                            None,
                                            Some((404, &body)),
                                        ));
                                    }
                                }
                                Ok(Err(QueryError::Message(message))) => failures.push(message),
                            }
                        }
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

/// `401` or `403` when a phrase expects authorize or scope to refuse the request.
fn expected_refusal(phrases: &[String]) -> Option<u16> {
    for phrase in phrases {
        if let Some(status) = crate::blocks::response_status(phrase) {
            if status == 401 || status == 403 {
                return Some(status);
            }
        }
    }
    None
}

/// Runs authorize, then scope. The first refusal wins. Scope may rewrite `params`.
fn refuse(
    query: &QueryDecl,
    headers: &HeaderView,
    params: &mut Map<String, Value>,
) -> Option<AuthFailure> {
    if let Some(hook) = query.authorize_hook() {
        if let Err(failure) = hook(headers) {
            return Some(failure);
        }
    }
    if let Some(hook) = query.scope_hook() {
        if let Err(failure) = hook(headers, params) {
            return Some(failure);
        }
    }
    None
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

    #[test]
    fn an_optional_parameter_is_declared_as_not_required() {
        let query = QueryDecl::new("Search").param("q").optional_param("page");
        let required: Vec<(&str, bool)> = query
            .params()
            .iter()
            .map(|param| (param.name, param.required))
            .collect();
        assert_eq!(required, [("q", true), ("page", false)]);
    }

    #[test]
    fn a_typed_parameter_carries_its_schema_and_aggregate_into_the_catalog() {
        let query = QueryDecl::new("Orders")
            .param("customer")
            .optional_param("page")
            .param_type::<u32>("page")
            .param_doc("page", "1-based page number")
            .param_id_of("customer", "Customer");
        let model = query.model();
        assert_eq!(model.params[1].schema["type"], "integer");
        assert_eq!(model.params[1].doc, "1-based page number");
        assert!(!model.params[1].required);
        assert_eq!(model.params[0].id_of.as_deref(), Some("Customer"));
        assert!(model.params[0].schema.is_null());
        let json = serde_json::to_value(&model.params[0]).unwrap();
        assert!(
            json.get("schema").is_none(),
            "an untyped parameter keeps the old shape"
        );
        let old: QueryParamModel =
            serde_json::from_value(json!({"name": "q", "doc": "", "required": true})).unwrap();
        assert!(old.schema.is_null() && old.id_of.is_none());
    }

    #[test]
    fn typing_an_undeclared_parameter_adds_it_as_required() {
        let query = QueryDecl::new("One").param_type::<u64>("n");
        assert_eq!(query.params().len(), 1);
        assert!(query.params()[0].required);
    }
}
