#![doc = include_str!("../README.md")]
//!
//! `triad-http`: expose registered aggregates over HTTP with [axum](https://docs.rs/axum).
//!
//! For an aggregate `A` mounted at `/accounts`:
//!
//! | Route | Meaning |
//! |---|---|
//! | `POST /accounts/{id}/commands` | Body is one command in serde's external tagging, e.g. `{"Deposit":{"amount_cents":500}}`. 200 → `{aggregate,id,version,events,state}`. |
//! | `GET /accounts/{id}` | 200 → `{aggregate,id,version,state}`; 404 `triad.not_found` if never written. |
//! | `GET /model` ([`model_routes`]) | The registry's catalog (location-free), so clients and agents can discover commands. |
//!
//! Errors are `application/problem+json` with a stable `code`. Domain errors use the HTTP
//! status declared on the error (`ErrorDecl::http`, default 422); `triad.*` errors use fixed
//! statuses (see [`status_for`]). The default routes read unauthenticated `x-actor` / `x-tenant`
//! headers. [`AggregateRoute::authorize`] is where a real auth layer supplies the [`Ctx`].

mod api;
mod chrome;
pub mod code;
mod endpoint;
mod explore;
mod explore_view;
pub mod flow;
mod shell;

pub use api::{Api, QueryRoute};
pub use chrome::{DashboardLink, ExplorerChrome};
pub use endpoint::{Endpoint, EndpointCtx, EndpointResponse, endpoint};
pub use explore_view::{explorer_banner, guide_body};
pub use shell::{Crumb, SHELL_CSS, Tabs, explorer_shell};

use std::marker::PhantomData;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};
use triad_core::catalog::Catalog;
use triad_core::{Aggregate, Ctx, DomainError};
use triad_runtime::{ExecError, ExecuteOptions, Runtime, Store};

/// Shared state of the routes: the runtime (store + catalog).
pub type Shared<S> = Arc<Runtime<S>>;

/// An `application/problem+json` response (RFC 9457) with a stable `code`.
#[derive(Debug)]
pub struct Problem {
    /// HTTP status.
    pub status: StatusCode,
    /// Stable code, e.g. `account.insufficient_funds` or `triad.conflict`.
    pub code: String,
    /// Human-readable detail.
    pub detail: String,
    /// What to do next, from the error declaration (if any).
    pub hint: Option<String>,
    /// The serialized domain error (extension member `error`), so clients and agents can read
    /// its fields, e.g. `{"InsufficientFunds":{"available_cents":500}}`.
    pub error: Option<Value>,
}

impl Problem {
    /// A problem with no hint and no `error` member.
    pub fn new(status: StatusCode, code: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            status,
            code: code.into(),
            detail: detail.into(),
            hint: None,
            error: None,
        }
    }

    /// Adds a `hint`.
    #[must_use]
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let mut body = json!({
            "type": "about:blank",
            "title": self.status.canonical_reason().unwrap_or("Error"),
            "status": self.status.as_u16(),
            "code": self.code,
            "detail": self.detail,
        });
        if let Some(hint) = self.hint {
            body["hint"] = Value::String(hint);
        }
        if let Some(error) = self.error {
            body["error"] = error;
        }
        let mut response = (self.status, Json(body)).into_response();
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/problem+json"),
        );
        // Clients can retry a conflict immediately and should back off when the store is down.
        // The pool's acquire timeout is what bounds `/readyz`; this header is for command calls.
        let retry_after = match self.code.as_str() {
            "triad.conflict" | "triad.idempotency_mismatch" => Some("0"),
            "triad.store_unavailable" => Some("1"),
            _ => None,
        };
        if let Some(seconds) = retry_after {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from_static(seconds));
        }
        response
    }
}

fn problem(status: StatusCode, code: &str, detail: impl Into<String>) -> Problem {
    Problem::new(status, code, detail)
}

/// HTTP status for an execution error. Domain errors use the declared status (default 422).
pub fn status_for<E: DomainError>(
    catalog: &Catalog,
    aggregate: &str,
    error: &ExecError<E>,
) -> StatusCode {
    match error {
        ExecError::Domain(e) => catalog
            .aggregate(aggregate)
            .and_then(|a| a.errors.iter().find(|d| d.code == e.code()))
            .and_then(|d| d.http)
            .and_then(|s| StatusCode::from_u16(s).ok())
            .unwrap_or(StatusCode::UNPROCESSABLE_ENTITY),
        ExecError::Conflict | ExecError::IdempotencyMismatch => StatusCode::CONFLICT,
        ExecError::Store(_) => StatusCode::SERVICE_UNAVAILABLE,
        ExecError::Unregistered(_)
        | ExecError::UndeclaredBehaviour(_)
        | ExecError::InvariantViolated(_)
        | ExecError::Corrupt(_)
        | ExecError::Panicked(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

/// Converts an execution error into a problem response.
///
/// Domain errors carry the declared `hint` and the serialized error as `error`. Store,
/// corruption, panic and registration failures get a generic `detail` (the full error is logged
/// with `tracing`), so backend messages never reach unauthenticated clients.
///
/// Prefer [`exec_problem_for`] when the aggregate name is already known: it does not need a
/// turbofish. This function remains for callers that have the aggregate type.
pub fn exec_problem<A: Aggregate, S: Store>(
    rt: &Runtime<S>,
    error: &ExecError<A::Error>,
) -> Problem {
    exec_problem_for(rt, A::NAME, error)
}

/// [`exec_problem`] with the aggregate name passed in, so Rust can infer the error type.
///
/// `exec_problem_for(&rt, "Tenant", &err)` compiles without `::<Tenant, _>`.
pub fn exec_problem_for<E, S>(rt: &Runtime<S>, aggregate: &str, error: &ExecError<E>) -> Problem
where
    E: DomainError + serde::Serialize,
    S: Store,
{
    let status = status_for(rt.catalog(), aggregate, error);
    let hint = match error {
        ExecError::Domain(e) => rt
            .catalog()
            .aggregate(aggregate)
            .and_then(|a| a.errors.iter().find(|d| d.code == e.code()))
            .map(|d| d.hint.clone())
            .filter(|h| !h.is_empty()),
        ExecError::Conflict => Some("Reload and retry the command.".to_owned()),
        ExecError::IdempotencyMismatch => {
            Some("Use a new Idempotency-Key for a different command.".to_owned())
        }
        _ => None,
    };
    let detail = match error {
        ExecError::Store(_)
        | ExecError::Corrupt(_)
        | ExecError::Unregistered(_)
        | ExecError::Panicked(_) => {
            tracing::error!(aggregate, code = error.code(), error = %error, "command failed");
            "internal error; see the server log".to_owned()
        }
        ExecError::UndeclaredBehaviour(_) | ExecError::InvariantViolated(_) => {
            tracing::error!(aggregate, code = error.code(), error = %error, "command failed");
            error.to_string()
        }
        _ => error.to_string(),
    };
    let serialized = match error {
        ExecError::Domain(e) => serde_json::to_value(e).ok(),
        _ => None,
    };
    Problem {
        status,
        code: error.code().to_owned(),
        detail,
        hint,
        error: serialized,
    }
}

fn parse_id<A: Aggregate>(raw: &str) -> Result<A::Id, Problem> {
    raw.parse::<A::Id>().map_err(|e| {
        problem(
            StatusCode::BAD_REQUEST,
            "triad.invalid_id",
            format!("invalid id `{raw}`: {e}"),
        )
    })
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// The `Ctx` for a request: the server clock (decided at the edge, never in `decide`) and the
/// optional `x-actor`, `x-tenant`, `x-correlation-id` and `x-causation-id` headers.
///
/// **None of these headers is authenticated.** Replace this with [`AggregateRoute::authorize`]
/// when the identity has to come from a real auth layer.
pub fn request_ctx(headers: &HeaderMap) -> Ctx {
    let mut ctx = Ctx::new(now_ms());
    if let Some(actor) = header_value(headers, "x-actor") {
        ctx = ctx.with_actor(actor);
    }
    if let Some(tenant) = header_value(headers, "x-tenant") {
        ctx = ctx.with_tenant(tenant);
    }
    if let Some(correlation) = header_value(headers, "x-correlation-id") {
        ctx = ctx.with_correlation_id(correlation);
    }
    if let Some(causation) = header_value(headers, "x-causation-id") {
        ctx = ctx.with_causation_id(causation);
    }
    ctx
}

fn header_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty())
}

fn expected_version(headers: &HeaderMap) -> Result<Option<u64>, Problem> {
    let Some(raw) = header_value(headers, "x-expected-version") else {
        return Ok(None);
    };
    raw.parse::<u64>().map(Some).map_err(|_| {
        problem(
            StatusCode::BAD_REQUEST,
            "triad.invalid_version",
            format!("x-expected-version `{raw}` is not an integer"),
        )
    })
}

type Authorize = Arc<dyn Fn(&HeaderMap) -> Result<Ctx, Problem> + Send + Sync>;
type MapId<A> = Arc<dyn Fn(&Ctx, &str) -> Result<<A as Aggregate>::Id, Problem> + Send + Sync>;

/// A builder for one aggregate's command and load routes.
///
/// [`aggregate_routes`] is this builder with the default authorize (unauthenticated headers)
/// and the default id parser (`str::parse`). Call [`authorize`](Self::authorize) and
/// [`map_id`](Self::map_id) when a route needs an authenticated tenant or a tenant-scoped id.
pub struct AggregateRoute<A: Aggregate, S> {
    base: String,
    authorize: Authorize,
    map_id: MapId<A>,
    /// `(command name, absolute path)` for each block route, already rebased onto [`base`](Self::base).
    commands: Vec<(String, String)>,
    _store: PhantomData<S>,
}

impl<A, S> AggregateRoute<A, S>
where
    A: Aggregate,
    S: Store + 'static,
{
    /// Routes under `base` (for example `"/accounts"`).
    pub fn new(base: impl Into<String>) -> Self {
        let base = base.into();
        Self {
            base: base.trim_end_matches('/').to_owned(),
            authorize: Arc::new(|headers| Ok(request_ctx(headers))),
            map_id: Arc::new(|_ctx, raw| parse_id::<A>(raw)),
            commands: Vec::new(),
            _store: PhantomData,
        }
    }

    /// Mounts each command block's own `POST` route (for example `/accounts/{id}/withdraw`).
    ///
    /// The body is the command input, not the externally tagged envelope. The generic
    /// `POST {base}/{id}/commands` route stays.
    #[must_use]
    pub fn command_routes(mut self, commands: Vec<(String, String)>) -> Self {
        self.commands = commands;
        self
    }

    /// Replaces context construction. Return a [`Problem`] to reject the request before `decide`.
    #[must_use]
    pub fn authorize<F>(mut self, authorize: F) -> Self
    where
        F: Fn(&HeaderMap) -> Result<Ctx, Problem> + Send + Sync + 'static,
    {
        self.authorize = Arc::new(authorize);
        self
    }

    /// Replaces id parsing. `ctx` is the value [`authorize`](Self::authorize) returned, so a
    /// tenant-scoped id can be built from the authenticated tenant and the path.
    #[must_use]
    pub fn map_id<F>(mut self, map_id: F) -> Self
    where
        F: Fn(&Ctx, &str) -> Result<A::Id, Problem> + Send + Sync + 'static,
    {
        self.map_id = Arc::new(map_id);
        self
    }

    /// The axum router. Its state is the shared runtime, same as [`aggregate_routes`].
    pub fn build(self) -> Router<Shared<S>> {
        let authorize = self.authorize;
        let map_id = self.map_id;
        let mut router =
            Router::new()
                .route(
                    &format!("{}/{{id}}/commands", self.base),
                    post({
                        let authorize = Arc::clone(&authorize);
                        let map_id = Arc::clone(&map_id);
                        move |state, path, headers, body| {
                            let authorize = Arc::clone(&authorize);
                            let map_id = Arc::clone(&map_id);
                            async move {
                                execute_hooked::<A, S>(
                                    state, path, headers, body, authorize, map_id,
                                )
                                .await
                            }
                        }
                    }),
                )
                .route(
                    &format!("{}/{{id}}", self.base),
                    get({
                        let authorize = Arc::clone(&authorize);
                        let map_id = Arc::clone(&map_id);
                        move |state, path, headers| {
                            let authorize = Arc::clone(&authorize);
                            let map_id = Arc::clone(&map_id);
                            async move {
                                load_hooked::<A, S>(state, path, headers, authorize, map_id).await
                            }
                        }
                    }),
                );
        for (name, path) in self.commands {
            let authorize = Arc::clone(&authorize);
            let map_id = Arc::clone(&map_id);
            router = router.route(
                &path,
                post(move |state, raw, headers, body| {
                    let authorize = Arc::clone(&authorize);
                    let map_id = Arc::clone(&map_id);
                    let name = name.clone();
                    async move {
                        execute_named::<A, S>(state, raw, headers, body, authorize, map_id, name)
                            .await
                    }
                }),
            );
        }
        router
    }
}

async fn execute_named<A, S>(
    state: State<Shared<S>>,
    raw: Path<String>,
    headers: HeaderMap,
    body: axum::body::Bytes,
    authorize: Authorize,
    map_id: MapId<A>,
    name: String,
) -> Result<Json<Value>, Problem>
where
    A: Aggregate,
    S: Store + 'static,
{
    let inner: Value = if body.is_empty() {
        Value::Object(serde_json::Map::new())
    } else {
        serde_json::from_slice(&body).map_err(|error| {
            problem(
                StatusCode::BAD_REQUEST,
                "triad.invalid_command",
                format!("{name} body is not JSON: {error}"),
            )
        })?
    };
    let tagged = serde_json::to_vec(&json!({ name: inner })).map_err(|error| {
        problem(
            StatusCode::BAD_REQUEST,
            "triad.invalid_command",
            error.to_string(),
        )
    })?;
    execute_hooked::<A, S>(state, raw, headers, tagged.into(), authorize, map_id).await
}

async fn execute_hooked<A, S>(
    State(rt): State<Shared<S>>,
    Path(raw_id): Path<String>,
    headers: HeaderMap,
    body: axum::body::Bytes,
    authorize: Authorize,
    map_id: MapId<A>,
) -> Result<Json<Value>, Problem>
where
    A: Aggregate,
    S: Store + 'static,
{
    let ctx = authorize(&headers)?;
    let id = map_id(&ctx, &raw_id)?;
    let expected = expected_version(&headers)?;
    let idempotency_key = header_value(&headers, "idempotency-key").map(str::to_owned);
    let command: A::Command = serde_json::from_slice(&body).map_err(|e| {
        let names = rt
            .catalog()
            .aggregate(A::NAME)
            .map(|a| {
                a.commands
                    .iter()
                    .map(|c| c.name.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        Problem {
            hint: Some(format!(
                "Send one command as {{\"<Name>\": {{..fields}}}}; commands: {names}. Schemas: GET /model"
            )),
            ..problem(
                StatusCode::BAD_REQUEST,
                "triad.invalid_command",
                e.to_string(),
            )
        }
    })?;
    let done = rt
        .execute_with::<A>(
            &id,
            &command,
            &ctx,
            ExecuteOptions {
                expected_version: expected,
                retry: None,
                idempotency_key,
            },
        )
        .await
        .map_err(|e| exec_problem_for::<A::Error, S>(&rt, A::NAME, &e))?;
    Ok(Json(json!({
        "aggregate": A::NAME,
        "id": id.to_string(),
        "version": done.version,
        "events": done.events,
        "state": done.state,
    })))
}

async fn load_hooked<A, S>(
    State(rt): State<Shared<S>>,
    Path(raw_id): Path<String>,
    headers: HeaderMap,
    authorize: Authorize,
    map_id: MapId<A>,
) -> Result<Json<Value>, Problem>
where
    A: Aggregate,
    S: Store + 'static,
{
    let ctx = authorize(&headers)?;
    let id = map_id(&ctx, &raw_id)?;
    let loaded = rt
        .load::<A>(&id)
        .await
        .map_err(|e| exec_problem_for::<A::Error, S>(&rt, A::NAME, &e))?;
    if loaded.version == 0 {
        return Err(problem(
            StatusCode::NOT_FOUND,
            "triad.not_found",
            format!("{} `{raw_id}` has never been written", A::NAME),
        ));
    }
    Ok(Json(json!({
        "aggregate": A::NAME,
        "id": id.to_string(),
        "version": loaded.version,
        "state": loaded.state,
    })))
}

/// Routes for one aggregate under `base` (e.g. `"/accounts"`).
///
/// The same router [`AggregateRoute::build`] returns with the default, unauthenticated
/// headers and `FromStr` ids. Use [`AggregateRoute`] when the route needs auth or a
/// tenant-scoped id.
pub fn aggregate_routes<A, S>(base: &str) -> Router<Shared<S>>
where
    A: Aggregate,
    S: Store + 'static,
{
    AggregateRoute::<A, S>::new(base).build()
}

/// `GET /model`: the catalog (location-free, with schemas).
pub fn model_routes<S: Store + 'static>() -> Router<Shared<S>> {
    Router::new().route(
        "/model",
        get(|State(rt): State<Shared<S>>| async move { Json(rt.catalog().without_locations()) }),
    )
}
