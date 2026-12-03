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
//! statuses (see [`status_for`]). There is **no authentication** in this crate: put it in front
//! (load balancer, middleware) before exposing a service.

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
use triad_runtime::{ExecError, Runtime, Store};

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
        ExecError::Conflict => StatusCode::CONFLICT,
        ExecError::Store(_) => StatusCode::SERVICE_UNAVAILABLE,
        ExecError::Unregistered(_)
        | ExecError::UndeclaredBehaviour(_)
        | ExecError::InvariantViolated(_)
        | ExecError::Corrupt(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

/// Converts an execution error into a problem response.
///
/// Domain errors carry the declared `hint` and the serialized error as `error`. Store,
/// corruption and registration failures get a generic `detail` (the full error is logged with
/// `tracing`), so backend messages never reach unauthenticated clients.
pub fn exec_problem<A: Aggregate, S: Store>(
    rt: &Runtime<S>,
    error: &ExecError<A::Error>,
) -> Problem {
    let status = status_for(rt.catalog(), A::NAME, error);
    let hint = match error {
        ExecError::Domain(e) => rt
            .catalog()
            .aggregate(A::NAME)
            .and_then(|a| a.errors.iter().find(|d| d.code == e.code()))
            .map(|d| d.hint.clone())
            .filter(|h| !h.is_empty()),
        ExecError::Conflict => Some("Reload and retry the command.".to_owned()),
        _ => None,
    };
    let detail = match error {
        ExecError::Store(_) | ExecError::Corrupt(_) | ExecError::Unregistered(_) => {
            tracing::error!(aggregate = A::NAME, code = error.code(), error = %error, "command failed");
            "internal error; see the server log".to_owned()
        }
        ExecError::UndeclaredBehaviour(_) | ExecError::InvariantViolated(_) => {
            tracing::error!(aggregate = A::NAME, code = error.code(), error = %error, "command failed");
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
/// optional `x-actor` header. **The header is not authenticated**; replace this with your
/// auth layer's identity in a real service.
pub fn request_ctx(headers: &HeaderMap) -> Ctx {
    let ctx = Ctx::new(now_ms());
    match headers.get("x-actor").and_then(|v| v.to_str().ok()) {
        Some(actor) if !actor.is_empty() => ctx.with_actor(actor),
        _ => ctx,
    }
}

async fn execute<A, S>(
    State(rt): State<Shared<S>>,
    Path(raw_id): Path<String>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Result<Json<Value>, Problem>
where
    A: Aggregate,
    S: Store + 'static,
{
    let id = parse_id::<A>(&raw_id)?;
    let command: A::Command = serde_json::from_slice(&body).map_err(|e| {
        let names = rt
            .catalog()
            .aggregate(A::NAME)
            .map(|a| a.commands.iter().map(|c| c.name.clone()).collect::<Vec<_>>().join(", "))
            .unwrap_or_default();
        Problem {
            hint: Some(format!(
                "Send one command as {{\"<Name>\": {{..fields}}}}; commands: {names}. Schemas: GET /model"
            )),
            ..problem(StatusCode::BAD_REQUEST, "triad.invalid_command", e.to_string())
        }
    })?;
    let ctx = request_ctx(&headers);
    let done = rt
        .execute::<A>(&id, &command, &ctx)
        .await
        .map_err(|e| exec_problem::<A, S>(&rt, &e))?;
    Ok(Json(json!({
        "aggregate": A::NAME,
        "id": raw_id,
        "version": done.version,
        "events": done.events,
        "state": done.state,
    })))
}

async fn load<A, S>(
    State(rt): State<Shared<S>>,
    Path(raw_id): Path<String>,
) -> Result<Json<Value>, Problem>
where
    A: Aggregate,
    S: Store + 'static,
{
    let id = parse_id::<A>(&raw_id)?;
    let loaded = rt
        .load::<A>(&id)
        .await
        .map_err(|e| exec_problem::<A, S>(&rt, &e))?;
    if loaded.version == 0 {
        return Err(problem(
            StatusCode::NOT_FOUND,
            "triad.not_found",
            format!("{} `{raw_id}` has never been written", A::NAME),
        ));
    }
    Ok(Json(json!({
        "aggregate": A::NAME,
        "id": raw_id,
        "version": loaded.version,
        "state": loaded.state,
    })))
}

/// Routes for one aggregate under `base` (e.g. `"/accounts"`).
pub fn aggregate_routes<A, S>(base: &str) -> Router<Shared<S>>
where
    A: Aggregate,
    S: Store + 'static,
{
    let base = base.trim_end_matches('/');
    Router::new()
        .route(&format!("{base}/{{id}}/commands"), post(execute::<A, S>))
        .route(&format!("{base}/{{id}}"), get(load::<A, S>))
}

/// `GET /model`: the catalog (location-free, with schemas).
pub fn model_routes<S: Store + 'static>() -> Router<Shared<S>> {
    Router::new().route(
        "/model",
        get(|State(rt): State<Shared<S>>| async move { Json(rt.catalog().without_locations()) }),
    )
}
