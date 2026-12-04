//! [`Api`]: one builder for a whole service's routes.

use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse};
use axum::routing::get;
use serde::Deserialize;
use serde_json::{Value, json};
use triad_core::catalog::Catalog;
use triad_core::openapi::{self, Options};
use triad_core::{Aggregate, Persistence};
use triad_runtime::{EnrichedEvent, EventMeta, LogRecord, Store};

use crate::{AggregateRoute, Problem, Shared, model_routes, problem};

/// Every route of a service in one builder: each aggregate's command and load routes,
/// `GET /model`, `GET /openapi.json` and, if asked for, the dev dashboard at `/_triad`.
///
/// ```
/// use std::sync::Arc;
/// use triad_http::Api;
/// use triad_runtime::{MemoryStore, Runtime};
///
/// let runtime = Arc::new(Runtime::new(&bank::app(), MemoryStore::new()));
/// let router: axum::Router = Api::new(runtime)
///     .aggregate::<bank::Account>() // POST /accounts/{id}/commands, GET /accounts/{id}
///     .build();                     // plus GET /model and GET /openapi.json
/// # let _ = router;
/// ```
///
/// An aggregate is mounted at [`openapi::default_base_path`] (kebab case, plural: `Account` →
/// `/accounts`, `LedgerEntry` → `/ledger-entries`) unless you give a base path or a configured
/// [`AggregateRoute`]. [`build`](Self::build) logs a warning for each aggregate in the app that
/// no route serves, and the OpenAPI document describes exactly the routes mounted.
pub struct Api<S> {
    runtime: Shared<S>,
    router: Router<Shared<S>>,
    mounted: Vec<(String, String)>,
    title: Option<String>,
    version: Option<String>,
    servers: Vec<String>,
    dashboard: bool,
}

impl<S: Store + 'static> Api<S> {
    /// An API over `runtime` with no aggregates mounted yet.
    pub fn new(runtime: Shared<S>) -> Self {
        Self {
            runtime,
            router: Router::new(),
            mounted: Vec::new(),
            title: None,
            version: None,
            servers: Vec::new(),
            dashboard: false,
        }
    }

    /// Mounts `A` at its default base path, with unauthenticated headers and `FromStr` ids.
    #[must_use]
    pub fn aggregate<A: Aggregate>(self) -> Self {
        let base = openapi::default_base_path(A::NAME);
        self.route(AggregateRoute::<A, S>::new(base))
    }

    /// Mounts `A` under `base` (for example `"/v1/accounts"`).
    #[must_use]
    pub fn aggregate_at<A: Aggregate>(self, base: &str) -> Self {
        self.route(AggregateRoute::<A, S>::new(base))
    }

    /// Mounts a configured route, for example one with
    /// [`authorize`](AggregateRoute::authorize) or [`map_id`](AggregateRoute::map_id).
    #[must_use]
    pub fn route<A: Aggregate>(mut self, route: AggregateRoute<A, S>) -> Self {
        self.mounted.push((A::NAME.to_owned(), route.base.clone()));
        self.router = self.router.merge(route.build());
        self
    }

    /// Title and version in the OpenAPI `info` object (default: the app name and `0.0.0`).
    #[must_use]
    pub fn info(mut self, title: impl Into<String>, version: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self.version = Some(version.into());
        self
    }

    /// Adds a server URL to the OpenAPI document (for example `https://api.example.com`).
    #[must_use]
    pub fn server(mut self, url: impl Into<String>) -> Self {
        self.servers.push(url.into());
        self
    }

    /// Mounts the dev dashboard at `/_triad`: browse the model, send commands, read a stream's
    /// events and tail the global log.
    ///
    /// **For local development only.** The dashboard's read routes skip
    /// [`authorize`](AggregateRoute::authorize) and show every stream and every stored event.
    /// Do not mount it in a deployed service; [`build`](Self::build) logs a warning when it is on.
    #[must_use]
    pub fn dev_dashboard(mut self) -> Self {
        self.dashboard = true;
        self
    }

    /// The `(aggregate, base path)` pairs mounted so far.
    #[must_use]
    pub fn mounted(&self) -> &[(String, String)] {
        &self.mounted
    }

    /// The finished router, with the runtime as its state.
    pub fn build(self) -> Router {
        let catalog = self.runtime.catalog();
        for model in &catalog.aggregates {
            if !self.mounted.iter().any(|(name, _)| *name == model.name) {
                tracing::warn!(
                    aggregate = %model.name,
                    "aggregate is registered but no HTTP route serves it; add `.aggregate::<{}>()`",
                    model.name
                );
            }
        }
        let options = Options {
            title: self.title,
            version: self.version,
            base_paths: self.mounted.clone(),
            servers: self.servers,
        };
        let document = Arc::new(openapi::document(
            &mounted_only(catalog, &self.mounted),
            &options,
        ));
        let mut router = self.router.merge(model_routes()).route(
            "/openapi.json",
            get(move || {
                let document = Arc::clone(&document);
                async move { Json(document.as_ref().clone()) }
            }),
        );
        if self.dashboard {
            tracing::warn!(
                "triad dev dashboard is mounted at /_triad; it is unauthenticated, do not deploy it"
            );
            router = router.merge(dashboard_routes::<S>(Arc::new(self.mounted)));
        }
        router.with_state(self.runtime)
    }
}

fn mounted_only(catalog: &Catalog, mounted: &[(String, String)]) -> Catalog {
    let mut catalog = catalog.without_locations();
    catalog
        .aggregates
        .retain(|model| mounted.iter().any(|(name, _)| *name == model.name));
    catalog
}

const DASHBOARD_HTML: &str = include_str!("dashboard.html");

fn dashboard_routes<S: Store + 'static>(mounted: Arc<Vec<(String, String)>>) -> Router<Shared<S>> {
    Router::new()
        .route(
            "/_triad",
            get(|| async { ([(header::CACHE_CONTROL, "no-store")], Html(DASHBOARD_HTML)) }),
        )
        .route(
            "/_triad/routes",
            get(move || {
                let mounted = Arc::clone(&mounted);
                async move {
                    Json(json!(
                        mounted
                            .iter()
                            .map(
                                |(aggregate, base)| json!({ "aggregate": aggregate, "base": base })
                            )
                            .collect::<Vec<_>>()
                    ))
                }
            }),
        )
        .route("/_triad/streams/{aggregate}/{id}", get(stream::<S>))
        .route("/_triad/log", get(log::<S>))
}

async fn stream<S: Store + 'static>(
    State(rt): State<Shared<S>>,
    Path((aggregate, id)): Path<(String, String)>,
) -> Result<Json<Value>, Problem> {
    let Some(model) = rt.catalog().aggregate(&aggregate) else {
        return Err(problem(
            StatusCode::NOT_FOUND,
            "triad.not_found",
            format!("no aggregate named `{aggregate}`"),
        ));
    };
    let store_error = |e: triad_runtime::StoreError| {
        problem(
            StatusCode::SERVICE_UNAVAILABLE,
            "triad.store_unavailable",
            e.to_string(),
        )
    };
    let body = match model.persistence {
        Persistence::EventSourced => {
            let events = rt
                .store()
                .load_enriched(&aggregate, &id)
                .await
                .map_err(store_error)?;
            json!({
                "aggregate": aggregate,
                "id": id,
                "persistence": "event_sourced",
                "version": events.last().map_or(0, |e| e.version),
                "events": events.iter().map(stream_event).collect::<Vec<_>>(),
            })
        }
        Persistence::StateStored => {
            let state = rt
                .store()
                .load_state(&aggregate, &id)
                .await
                .map_err(store_error)?;
            json!({
                "aggregate": aggregate,
                "id": id,
                "persistence": "state_stored",
                "version": state.as_ref().map_or(0, |(v, _)| *v),
                "state": state.map(|(_, s)| s),
            })
        }
    };
    Ok(Json(body))
}

#[derive(Deserialize)]
struct LogQuery {
    after: Option<u64>,
    limit: Option<u32>,
}

async fn log<S: Store + 'static>(
    State(rt): State<Shared<S>>,
    Query(query): Query<LogQuery>,
) -> impl IntoResponse {
    let limit = query.limit.unwrap_or(50).clamp(1, 500);
    match rt.store().read_all(query.after.unwrap_or(0), limit).await {
        Ok(records) => Ok(Json(json!({
            "records": records.iter().map(log_record).collect::<Vec<_>>(),
        }))),
        Err(e) => Err(problem(
            StatusCode::SERVICE_UNAVAILABLE,
            "triad.store_unavailable",
            e.to_string(),
        )),
    }
}

fn meta(meta: &EventMeta) -> Value {
    json!({
        "actor": meta.actor,
        "tenant": meta.tenant,
        "correlation_id": meta.correlation_id,
        "causation_id": meta.causation_id,
    })
}

fn stream_event(event: &EnrichedEvent) -> Value {
    json!({
        "version": event.version,
        "event_id": event.event_id,
        "event_type": event.event_type,
        "schema_version": event.schema_version,
        "payload": event.payload,
        "meta": meta(&event.meta),
    })
}

fn log_record(record: &LogRecord) -> Value {
    json!({
        "position": record.position,
        "event_id": record.event_id,
        "aggregate": record.aggregate,
        "stream_id": record.stream_id,
        "stream_version": record.stream_version,
        "event_type": record.event_type,
        "schema_version": record.schema_version,
        "payload": record.payload,
        "meta": meta(&record.meta),
    })
}
