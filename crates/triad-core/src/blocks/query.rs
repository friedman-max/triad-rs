//! A query block. It builds a [`QueryDecl`](crate::QueryDecl); it does not fork one.

use std::sync::Arc;

use serde_json::{Map, Value};

use crate::projection::Projection;
use crate::query::{HeaderView, QueryDecl, QueryError, QueryScenario};

/// A refusal from [`.authorize`](Query::authorize), mapped to problem+json by `triad-http`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// HTTP status.
    pub status: u16,
    /// What the caller should see.
    pub detail: String,
}

impl Problem {
    /// 401.
    #[must_use]
    pub fn unauthorized(detail: impl Into<String>) -> Self {
        Self {
            status: 401,
            detail: detail.into(),
        }
    }

    /// Any other status.
    #[must_use]
    pub fn new(status: u16, detail: impl Into<String>) -> Self {
        Self {
            status,
            detail: detail.into(),
        }
    }
}

/// A query over projection `R`.
pub struct Query<R> {
    decl: QueryDecl,
    _row: std::marker::PhantomData<R>,
}

impl<R> std::fmt::Debug for Query<R> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Query")
            .field("name", &self.decl.name())
            .finish()
    }
}

/// A query named `name` that reads projection `R`.
///
/// [`.by_key`](Query::by_key) installs the select function: the row at that parameter, or
/// not-found. A query that needs a different shape can still use [`QueryDecl::select`].
pub fn query<R: Projection>(name: &'static str) -> Query<R> {
    Query {
        decl: QueryDecl::new(name).reads::<R>().http_phrases(),
        _row: std::marker::PhantomData,
    }
}

impl<R: Projection> Query<R> {
    /// `GET` route, for example `"/accounts/{id}/balance"`.
    #[must_use]
    pub fn get(mut self, path: impl Into<String>) -> Self {
        self.decl = self.decl.route(path);
        self
    }

    /// Catalog and OpenAPI summary.
    #[must_use]
    pub fn summary(mut self, summary: &'static str) -> Self {
        self.decl = self.decl.doc(summary);
        self
    }

    /// The parameter that is the row key. A missing row is 404.
    #[must_use]
    pub fn by_key(mut self, param: &'static str) -> Self {
        self.decl = self.decl.param(param).by_key(param).select(
            move |rows: &std::collections::BTreeMap<String, R>, params: &Map<String, Value>| {
                let id = params.get(param).and_then(Value::as_str).unwrap_or("");
                rows.get(id).cloned().ok_or(QueryError::NotFound)
            },
        );
        self
    }

    /// Explains a parameter. See [`QueryDecl::param_doc`].
    #[must_use]
    pub fn param_doc(mut self, name: &'static str, doc: &'static str) -> Self {
        self.decl = self.decl.param_doc(name, doc);
        self
    }

    /// Gives a parameter a type for the catalog, OpenAPI and the dev dashboard. See
    /// [`QueryDecl::param_type`].
    #[must_use]
    pub fn param_type<T: schemars::JsonSchema>(mut self, name: &'static str) -> Self {
        self.decl = self.decl.param_type::<T>(name);
        self
    }

    /// Says a parameter takes a stream id of `aggregate`. See [`QueryDecl::param_id_of`].
    #[must_use]
    pub fn param_id_of(mut self, name: &'static str, aggregate: &'static str) -> Self {
        self.decl = self.decl.param_id_of(name, aggregate);
        self
    }

    /// Hides a by-key row when `allow` is false. Call it after [`by_key`](Self::by_key).
    #[must_use]
    pub fn keep_row<F>(mut self, allow: F) -> Self
    where
        F: Fn(&R, &serde_json::Map<String, serde_json::Value>) -> bool + Send + Sync + 'static,
    {
        self.decl = self.decl.keep_row(allow);
        self
    }

    /// Marks the query live. A page subscribes with [`crate::QueryDecl::live`]'s route.
    #[must_use]
    pub fn live(mut self) -> Self {
        self.decl = self.decl.live();
        self
    }

    /// Rejects the request before the query runs. Headers are the raw request headers.
    #[must_use]
    pub fn authorize<F>(mut self, authorize: F) -> Self
    where
        F: Fn(&HeaderView) -> Result<(), Problem> + Send + Sync + 'static,
    {
        self.decl = self.decl.authorize(Arc::new(move |headers| {
            authorize(headers).map_err(|problem| crate::query::AuthFailure {
                status: problem.status,
                detail: problem.detail,
            })
        }));
        self
    }

    /// Rewrites parameters after authorize (a tenant-scoped id, for example).
    #[must_use]
    pub fn scope<F>(mut self, scope: F) -> Self
    where
        F: Fn(&HeaderView, &mut Map<String, Value>) -> Result<(), Problem> + Send + Sync + 'static,
    {
        self.decl = self.decl.scope(Arc::new(move |headers, params| {
            scope(headers, params).map_err(|problem| crate::query::AuthFailure {
                status: problem.status,
                detail: problem.detail,
            })
        }));
        self
    }

    /// Scenarios. `then("response status is 200")` covers the route; a by-key query also needs
    /// 404, and [`.authorize`](Self::authorize) needs 401.
    #[must_use]
    pub fn behaviors<F>(mut self, build: F) -> Self
    where
        F: Fn(&dyn Fn(&str) -> QueryDraft<R>) -> Vec<QueryBehavior<R>>,
    {
        let start = |name: &str| QueryDraft::new(name);
        for behavior in build(&start) {
            self.decl = self.decl.scenario(behavior.into_scenario());
        }
        self
    }
}

impl<R: Projection> From<Query<R>> for QueryDecl {
    fn from(query: Query<R>) -> Self {
        query.decl
    }
}

/// A query scenario before its expectation.
pub struct QueryDraft<R> {
    name: String,
    source: Option<&'static std::panic::Location<'static>>,
    events: Vec<(String, String, Value)>,
    params: Map<String, Value>,
    headers: Vec<(String, String)>,
    phrases: Vec<String>,
    row: Option<R>,
    not_found: bool,
}

/// Collected phrases on a query scenario. Built by [`QueryDraft::then`].
pub struct QueryBehavior<R> {
    draft: QueryDraft<R>,
}

impl<R: Serialize> QueryDraft<R> {
    fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            source: None,
            events: Vec::new(),
            params: Map::new(),
            headers: Vec::new(),
            phrases: Vec::new(),
            row: None,
            not_found: false,
        }
    }

    /// One past event on `stream` for aggregate `A`.
    #[must_use]
    #[track_caller]
    pub fn given<A>(mut self, stream: impl Into<String>, event: impl serde::Serialize) -> Self
    where
        A: super::Aggregate,
    {
        self.source.get_or_insert(std::panic::Location::caller());
        let payload = serde_json::to_value(&event).unwrap_or(Value::Null);
        self.events
            .push((A::NAME.to_owned(), stream.into(), payload));
        self
    }

    /// A path or query parameter.
    #[must_use]
    #[track_caller]
    pub fn param(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.source.get_or_insert(std::panic::Location::caller());
        self.params.insert(name.into(), Value::String(value.into()));
        self
    }

    /// A request header. The 200 scenario of an authorized query sends the header; the 401
    /// scenario does not.
    #[must_use]
    #[track_caller]
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.source.get_or_insert(std::panic::Location::caller());
        self.headers.push((name.into(), value.into()));
        self
    }

    /// The row the query returns, and the first phrase.
    #[must_use]
    #[track_caller]
    pub fn then_row(mut self, row: R, phrase: impl Into<String>) -> QueryBehavior<R> {
        self.source.get_or_insert(std::panic::Location::caller());
        self.row = Some(row);
        self.phrases.push(phrase.into());
        QueryBehavior { draft: self }
    }

    /// The first phrase. `response status is 404` expects not-found; `401` expects authorize
    /// to refuse.
    #[must_use]
    #[track_caller]
    pub fn then(mut self, phrase: impl Into<String>) -> QueryBehavior<R> {
        self.source.get_or_insert(std::panic::Location::caller());
        let phrase = phrase.into();
        if super::phrase::response_status(&phrase) == Some(404) {
            self.not_found = true;
        }
        self.phrases.push(phrase);
        QueryBehavior { draft: self }
    }
}

impl<R> QueryBehavior<R> {
    /// Another phrase.
    #[must_use]
    pub fn and(mut self, phrase: impl Into<String>) -> Self {
        let phrase = phrase.into();
        if super::phrase::response_status(&phrase) == Some(404) {
            self.draft.not_found = true;
        }
        self.draft.phrases.push(phrase);
        self
    }

    fn into_scenario(self) -> QueryScenario
    where
        R: serde::Serialize,
    {
        let draft = self.draft;
        let mut scenario = QueryScenario::new(draft.name);
        if let Some(source) = draft.source {
            scenario = scenario.at(source);
        }
        for (aggregate, stream, payload) in draft.events {
            scenario = scenario.given(aggregate, stream, payload);
        }
        if !draft.params.is_empty() {
            scenario = scenario.params(Value::Object(draft.params));
        }
        scenario = scenario.phrases(draft.phrases).headers(draft.headers);
        if let Some(row) = draft.row {
            scenario = scenario.expect(row);
        } else if draft.not_found {
            scenario = scenario.expect_not_found();
        }
        scenario
    }
}

use serde::Serialize;
