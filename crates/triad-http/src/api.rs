//! [`Api`]: one builder for a whole service's routes.

use std::collections::HashMap;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::{Path, Query, RawPathParams, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::get;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use triad_core::catalog::Catalog;
use triad_core::openapi::{self, Options};
use triad_core::query::HeaderView;
use triad_core::{Aggregate, Persistence};
use triad_runtime::{EventMeta, LogRecord, QueryExecError, Store};

use crate::chrome::{ExplorerChrome, is_app_path};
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
    queries: Vec<MountedQuery>,
    /// Same-origin links shown in the explorer nav. Empty for an app with no other surface.
    links: Vec<crate::chrome::DashboardLink>,
    /// Replaces `/_triad/x/guide` when the app has its own combined walkthrough.
    walkthrough: Option<String>,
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
            queries: Vec::new(),
            links: Vec::new(),
            walkthrough: None,
        }
    }

    /// Merges an [`endpoint`](crate::endpoint) (health, export, webhook) into the router.
    #[must_use]
    pub fn endpoint(mut self, endpoint: crate::Endpoint) -> Self {
        self.router = self.router.merge(endpoint.router());
        self
    }

    /// Mounts a declared query. Nothing is mounted until this is called, even when the catalog
    /// lists the query. The default authorize accepts the request; use
    /// [`QueryRoute::authorize`](QueryRoute::authorize) for a real check.
    #[must_use]
    pub fn query(self, name: impl Into<String>) -> Self {
        let name = name.into();
        let mut route = QueryRoute::new(name.clone());
        if let Some(declaration) = self
            .runtime
            .queries()
            .iter()
            .find(|query| query.name() == name)
        {
            if let Some(hook) = declaration.authorize_hook().cloned() {
                route = route.authorize(move |headers| {
                    hook(&header_view(headers)).map_err(|failure| {
                        Problem::new(
                            StatusCode::from_u16(failure.status)
                                .unwrap_or(StatusCode::UNAUTHORIZED),
                            "triad.unauthorized",
                            failure.detail,
                        )
                    })
                });
            }
            if let Some(hook) = declaration.scope_hook().cloned() {
                route = route.scope(move |headers, params| {
                    hook(&header_view(headers), params).map_err(|failure| {
                        Problem::new(
                            StatusCode::from_u16(failure.status).unwrap_or(StatusCode::BAD_REQUEST),
                            "triad.unauthorized",
                            failure.detail,
                        )
                    })
                });
            }
        }
        self.query_route(route)
    }

    /// Mounts a query with its own authorize and parameter scope.
    #[must_use]
    pub fn query_route(mut self, route: QueryRoute<S>) -> Self {
        self.queries.push(MountedQuery {
            name: route.name,
            authorize: route.authorize,
            scope: route.scope,
        });
        self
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
        let base = route.base.clone();
        self.mounted.push((A::NAME.to_owned(), base.clone()));
        let commands = block_command_paths(self.runtime.catalog(), A::NAME, &base);
        self.router = self.router.merge(route.command_routes(commands).build());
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

    /// A nav link from the explorer to another surface of this app, such as `/` or `/admin`.
    ///
    /// The href has to be a same-origin path. Anything else is ignored, so a plain app that
    /// never calls this shows no storefront or back-office link. Call it with
    /// [`dev_dashboard`](Self::dev_dashboard); it does nothing when the dashboard is off.
    #[must_use]
    pub fn dashboard_link(mut self, href: impl Into<String>, label: impl Into<String>) -> Self {
        let href = href.into();
        let label = label.into();
        if !is_app_path(&href) {
            tracing::warn!(href = %href, "dashboard link ignored; href must be a same-origin path");
            return self;
        }
        if label.is_empty() || label.chars().any(char::is_control) {
            tracing::warn!("dashboard link ignored; the label must be non-empty text");
            return self;
        }
        self.links
            .push(crate::chrome::DashboardLink { href, label });
        self
    }

    /// Where the Guide entry, `/_triad`, `/_triad#guide`, `/_triad#tour` and `/_triad/x/guide` go.
    ///
    /// Unset, that place is the guide rendered at `/_triad/x/guide`. An app with its
    /// own journeys (Pawtrace's `/_triad/tour`) sets this so the guide and the tour are one page.
    /// The path has to be same-origin. Call it with [`dev_dashboard`](Self::dev_dashboard).
    #[must_use]
    pub fn walkthrough(mut self, path: impl Into<String>) -> Self {
        let path = path.into();
        if is_app_path(&path) {
            self.walkthrough = Some(path);
        } else {
            tracing::warn!(path = %path, "walkthrough path ignored; it must be a same-origin path");
        }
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
        let query_names: Vec<String> = self
            .queries
            .iter()
            .map(|query| query.name.clone())
            .collect();
        let document = Arc::new(openapi::document(
            &mounted_only(catalog, &self.mounted, &query_names),
            &options,
        ));
        let mut router = self.router.merge(model_routes()).route(
            "/openapi.json",
            get(move || {
                let document = Arc::clone(&document);
                async move { Json(document.as_ref().clone()) }
            }),
        );
        let queries = self.queries.clone();
        router = router.merge(query_routes::<S>(self.runtime.catalog(), self.queries));
        if self.dashboard {
            tracing::warn!(
                "triad dev dashboard is mounted at /_triad; it is unauthenticated, do not deploy it"
            );
            let guide_href = self
                .walkthrough
                .clone()
                .unwrap_or_else(|| crate::chrome::GUIDE_PATH.to_owned());
            router = router.merge(dashboard_routes::<S>(
                Arc::new(self.mounted),
                Arc::new(queries),
                ExplorerChrome {
                    guide_href,
                    surfaces: self.links,
                    app: self.runtime.catalog().app.clone(),
                    components: false,
                },
            ));
        }
        router.with_state(self.runtime)
    }
}

/// One mounted query. The declaration stays in the catalog whether or not this is built.
pub struct QueryRoute<S> {
    name: String,
    authorize: QueryAuthorize,
    scope: QueryScope,
    _store: std::marker::PhantomData<S>,
}

pub(crate) type QueryAuthorize = Arc<dyn Fn(&HeaderMap) -> Result<(), Problem> + Send + Sync>;
pub(crate) type QueryScope =
    Arc<dyn Fn(&HeaderMap, &mut Map<String, Value>) -> Result<(), Problem> + Send + Sync>;

#[derive(Clone)]
pub(crate) struct MountedQuery {
    pub(crate) name: String,
    pub(crate) authorize: QueryAuthorize,
    pub(crate) scope: QueryScope,
}

impl<S> Clone for QueryRoute<S> {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            authorize: Arc::clone(&self.authorize),
            scope: Arc::clone(&self.scope),
            _store: std::marker::PhantomData,
        }
    }
}

impl<S> QueryRoute<S> {
    /// Mounts the query named `name` from the catalog. The request is accepted as-is.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            authorize: Arc::new(|_| Ok(())),
            scope: Arc::new(|_, _| Ok(())),
            _store: std::marker::PhantomData,
        }
    }

    /// Rejects the request before the query runs. Use this for authentication.
    #[must_use]
    pub fn authorize<F>(mut self, authorize: F) -> Self
    where
        F: Fn(&HeaderMap) -> Result<(), Problem> + Send + Sync + 'static,
    {
        self.authorize = Arc::new(authorize);
        self
    }

    /// Rewrites query parameters after authorize. A tenant-scoped id is built here, the way
    /// [`AggregateRoute::map_id`](crate::AggregateRoute::map_id) scopes a command id.
    #[must_use]
    pub fn scope<F>(mut self, scope: F) -> Self
    where
        F: Fn(&HeaderMap, &mut Map<String, Value>) -> Result<(), Problem> + Send + Sync + 'static,
    {
        self.scope = Arc::new(scope);
        self
    }

    /// Catalog name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Runs [`authorize`](Self::authorize).
    ///
    /// # Errors
    /// The hook refused the request.
    pub fn authorize_request(&self, headers: &HeaderMap) -> Result<(), Problem> {
        (self.authorize)(headers)
    }

    /// Runs [`scope`](Self::scope) on parameters already taken from the request.
    ///
    /// # Errors
    /// The hook refused the request.
    pub fn scope_params(
        &self,
        headers: &HeaderMap,
        params: &mut Map<String, Value>,
    ) -> Result<(), Problem> {
        (self.scope)(headers, params)
    }
}

pub(crate) fn header_view(headers: &HeaderMap) -> HeaderView {
    HeaderView::new(headers.iter().filter_map(|(name, value)| {
        value
            .to_str()
            .ok()
            .map(|text| (name.as_str().to_owned(), text.to_owned()))
    }))
}

/// Rebases a block route onto the mount path. `/accounts/{id}/withdraw` mounted at
/// `/api/accounts` becomes `/api/accounts/{id}/withdraw`.
fn block_command_paths(catalog: &Catalog, aggregate: &str, base: &str) -> Vec<(String, String)> {
    let Some(model) = catalog.aggregate(aggregate) else {
        return Vec::new();
    };
    model
        .commands
        .iter()
        .filter_map(|command| {
            let route = command.route.as_deref()?;
            let path = match route.split_once("/{id}") {
                Some((_, suffix)) => format!("{base}/{{id}}{suffix}"),
                None => route.to_owned(),
            };
            Some((command.name.clone(), path))
        })
        .collect()
}

fn query_routes<S: Store + 'static>(
    catalog: &Catalog,
    mounted: Vec<MountedQuery>,
) -> Router<Shared<S>> {
    let mut router = Router::new();
    for query in mounted {
        let Some(model) = catalog
            .queries
            .iter()
            .find(|model| model.name == query.name)
        else {
            tracing::warn!(query = %query.name, "query is not in the catalog; it was not mounted");
            continue;
        };
        let path = model.route.clone();
        let name = query.name.clone();
        let authorize = Arc::clone(&query.authorize);
        let scope = Arc::clone(&query.scope);
        router =
            router.route(
                &path,
                get(
                    move |State(rt): State<Shared<S>>,
                          headers: HeaderMap,
                          path: RawPathParams,
                          Query(fields): Query<HashMap<String, String>>| {
                        let name = name.clone();
                        let authorize = Arc::clone(&authorize);
                        let scope = Arc::clone(&scope);
                        async move {
                            run_query(rt, &name, &headers, path, fields, &authorize, &scope).await
                        }
                    },
                ),
            );
    }
    router
}

pub(crate) async fn run_query<S: Store>(
    rt: Shared<S>,
    name: &str,
    headers: &HeaderMap,
    path: RawPathParams,
    fields: HashMap<String, String>,
    authorize: &QueryAuthorize,
    scope: &QueryScope,
) -> Result<Json<Value>, Problem> {
    authorize(headers)?;
    let mut params = Map::new();
    for (key, value) in &path {
        params.insert((*key).to_owned(), Value::String((*value).to_owned()));
    }
    for (key, value) in fields {
        params.entry(key).or_insert(Value::String(value));
    }
    scope(headers, &mut params)?;
    match rt.query(name, &Value::Object(params)).await {
        Ok(body) => Ok(Json(body)),
        Err(QueryExecError::NotFound) => Err(problem(
            StatusCode::NOT_FOUND,
            "triad.not_found",
            format!("query `{name}` found no row"),
        )),
        Err(QueryExecError::Unknown(missing)) => Err(problem(
            StatusCode::NOT_FOUND,
            "triad.not_found",
            format!("no query named `{missing}`"),
        )),
        Err(QueryExecError::Rebuilding {
            projection,
            active_version,
        }) => Err(problem(
            StatusCode::SERVICE_UNAVAILABLE,
            "triad.projection_rebuilding",
            format!(
                "projection `{projection}` is rebuilding; reads still use version {active_version}"
            ),
        )),
        Err(QueryExecError::Message(message)) => {
            Err(problem(StatusCode::BAD_REQUEST, "triad.query", message))
        }
        Err(QueryExecError::Projection(error)) => Err(problem(
            StatusCode::SERVICE_UNAVAILABLE,
            "triad.store_unavailable",
            error.to_string(),
        )),
    }
}

fn mounted_only(catalog: &Catalog, mounted: &[(String, String)], queries: &[String]) -> Catalog {
    let mut catalog = catalog.without_locations();
    catalog
        .aggregates
        .retain(|model| mounted.iter().any(|(name, _)| *name == model.name));
    catalog
        .queries
        .retain(|query| queries.iter().any(|name| name == &query.name));
    catalog
}

const DASHBOARD_HTML: &str = include_str!("dashboard.html");
/// The dashboard's script, a file of its own so a `script-src 'self'` policy allows it.
const DASHBOARD_JS: &str = include_str!("dashboard.js");

fn dashboard_routes<S: Store + 'static>(
    mounted: Arc<Vec<(String, String)>>,
    queries: Arc<Vec<MountedQuery>>,
    chrome: ExplorerChrome,
) -> Router<Shared<S>> {
    let explore_mounted = Arc::clone(&mounted);
    // The same shell as `/_triad/x` and an app's walkthrough; `dashboard.js` fills the trail.
    let dashboard: Arc<str> = DASHBOARD_HTML
        .replace("__SHELL_CSS__", crate::shell::SHELL_CSS)
        .replace(
            "__SHELL__",
            &crate::shell::explorer_shell("", crate::shell::Tabs::Explorer, &chrome, &[])
                .into_string(),
        )
        .into();
    let layered = chrome.clone();
    Router::new()
        .route(
            "/_triad",
            get(move || {
                let html = Arc::clone(&dashboard);
                async move {
                    (
                        [(header::CACHE_CONTROL, "no-store")],
                        Html(html.to_string()),
                    )
                }
            }),
        )
        .route(
            "/_triad/x/guide",
            get({
                let mounted = Arc::clone(&mounted);
                move |state| {
                    let mounted = Arc::clone(&mounted);
                    async move { guide_page(state, mounted).await }
                }
            }),
        )
        .route(
            "/_triad/dashboard.js",
            get(|| async {
                (
                    [
                        (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
                        (header::CACHE_CONTROL, "no-store"),
                    ],
                    DASHBOARD_JS,
                )
            }),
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
        .merge(crate::explore::routes::<S>(explore_mounted, queries))
        .route("/_triad/streams", get(streams::<S>))
        .route("/_triad/streams/{aggregate}/{id}", get(stream::<S>))
        .route(
            "/_triad/streams/{aggregate}/{id}/at/{version}",
            get(state_at::<S>),
        )
        .route("/_triad/log", get(log::<S>))
        .route("/_triad/projections", get(projections::<S>))
        .route("/_triad/projections/{name}/rows", get(projection_rows::<S>))
        .route(
            "/_triad/model",
            get(|State(rt): State<Shared<S>>| async move {
                (
                    [(header::CACHE_CONTROL, "no-store")],
                    Json(rt.catalog().clone()),
                )
            }),
        )
        .route("/_triad/source", get(source::<S>))
        .route("/_triad/trace/{position}", get(trace::<S>))
        .route("/_triad/flow.svg", get(flow_svg))
        .route(
            "/_triad/flow.json",
            get(|| async {
                Json(json!(
                    crate::flow::Stage::ALL
                        .iter()
                        .map(|stage| json!({
                            "id": stage.id(),
                            "title": stage.title(),
                            "caption": stage.caption(),
                            "explain": stage.explain(),
                        }))
                        .collect::<Vec<_>>()
                ))
            }),
        )
        .layer(axum::middleware::from_fn(move |request, next: Next| {
            let chrome = layered.clone();
            async move { crate::chrome::scope(chrome, next.run(request)).await }
        }))
}

async fn guide_page<S: Store>(
    State(rt): State<Shared<S>>,
    routes: Arc<Vec<(String, String)>>,
) -> Response {
    let chrome = crate::chrome::current();
    if chrome.guide_href != crate::chrome::GUIDE_PATH {
        return Redirect::to(&chrome.guide_href).into_response();
    }
    let pairs: Vec<(&str, &str)> = routes
        .iter()
        .map(|(name, base)| (name.as_str(), base.as_str()))
        .collect();
    (
        [(header::CACHE_CONTROL, "no-store")],
        crate::explore_view::guide_page(rt.catalog(), &pairs),
    )
        .into_response()
}

#[derive(Deserialize)]
struct FlowQuery {
    on: Option<String>,
}

/// The flow diagram, standalone: its stylesheet inside, with dark colors when the viewer
/// prefers them.
async fn flow_svg(Query(query): Query<FlowQuery>) -> impl IntoResponse {
    let on = crate::flow::parse_stages(query.on.as_deref().unwrap_or(""));
    let picture = crate::flow::svg(&on);
    let style = format!(
        "<style>{}@media (prefers-color-scheme: dark){{.flow{{--flow-box:#27272a;--flow-line:#71717a;\
         --flow-ink:#f4f4f5;--flow-muted:#a1a1aa;--flow-on:#1e3a8a;--flow-accent:#60a5fa}}}}</style>",
        crate::flow::CSS
    );
    let body = picture.replacen("<defs>", &format!("{style}<defs>"), 1);
    (
        [
            (header::CONTENT_TYPE, "image/svg+xml"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
}

/// Every `file:line` the catalog records: registrations and scenarios. The source route
/// serves these and nothing else.
fn catalog_locations(catalog: &Catalog) -> Vec<&str> {
    let mut at: Vec<&str> = Vec::new();
    for aggregate in &catalog.aggregates {
        at.push(&aggregate.registered_at);
        at.extend(aggregate.scenarios.iter().map(|s| s.source.as_str()));
    }
    for projection in &catalog.projections {
        at.push(&projection.registered_at);
        at.extend(projection.scenarios.iter().map(|s| s.source.as_str()));
    }
    for query in &catalog.queries {
        at.extend(query.scenarios.iter().map(|s| s.source.as_str()));
    }
    at.retain(|at| !at.is_empty());
    at
}

/// Where a catalog path is on this machine: relative to the working directory or one of its
/// parents (a workspace member's paths are relative to the workspace root), or to
/// `TRIAD_SOURCE_ROOT`.
fn find_source(file: &str) -> Option<std::path::PathBuf> {
    let path = std::path::Path::new(file);
    if path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return None;
    }
    let mut roots: Vec<std::path::PathBuf> = Vec::new();
    if let Some(root) = std::env::var_os("TRIAD_SOURCE_ROOT") {
        roots.push(root.into());
    }
    if let Ok(cwd) = std::env::current_dir() {
        roots.extend(cwd.ancestors().take(8).map(std::path::Path::to_path_buf));
    }
    roots
        .into_iter()
        .map(|root| root.join(path))
        .find(|candidate| candidate.is_file())
}

#[derive(Deserialize)]
struct SourceQuery {
    at: String,
}

/// The code at a catalog location, highlighted: `?at=src/cart.rs:42`.
async fn source<S: Store + 'static>(
    State(rt): State<Shared<S>>,
    Query(query): Query<SourceQuery>,
) -> Result<Json<Value>, Problem> {
    if !catalog_locations(rt.catalog()).contains(&query.at.as_str()) {
        return Err(problem(
            StatusCode::NOT_FOUND,
            "triad.not_found",
            format!("`{}` is not a location in the catalog", query.at),
        ));
    }
    let (file, line) = query
        .at
        .rsplit_once(':')
        .and_then(|(file, line)| Some((file, line.parse::<usize>().ok()?)))
        .ok_or_else(|| {
            problem(
                StatusCode::BAD_REQUEST,
                "triad.bad_request",
                "expected `file:line`",
            )
        })?;
    let unavailable = || {
        problem(
            StatusCode::NOT_FOUND,
            "triad.source_unavailable",
            format!("`{file}` is not on this machine; source is shown when the app runs from its workspace"),
        )
        .with_hint("Run from the repository, or set TRIAD_SOURCE_ROOT to it.")
    };
    let path = find_source(file).ok_or_else(unavailable)?;
    // A source file is small and this route is for local development: read it in place.
    let text = std::fs::read_to_string(&path)
        .ok()
        .ok_or_else(unavailable)?;
    let snippet = crate::code::snippet_at(&text, line).ok_or_else(unavailable)?;
    Ok(Json(json!({
        "file": file,
        "line": line,
        "start": snippet.start,
        "end": snippet.end,
        "code": snippet.code,
        "html": crate::code::highlight_rust(&snippet.code),
    })))
}

/// The most events one trace page returns. `?from=` asks for the next page.
const TRACE_PAGE: usize = 200;

#[derive(Deserialize, Default)]
pub(crate) struct TraceQuery {
    /// Index into the walk (depth first, oldest child first) where this page starts.
    #[serde(default)]
    pub(crate) from: usize,
}

/// One event's chain: walk `causation_id` up to the event a person or the seed caused, then
/// down to everything that followed from it. Each event says which commands may have emitted
/// it, which process sent it, and which projections and queries read it.
///
/// The walk is a lookup by event id and causation id, not a window of positions.
///
/// A trace longer than one page is paged: the body's `next` is the `?from=` of the next page,
/// and `null` on the last one.
async fn trace<S: Store + 'static>(
    State(rt): State<Shared<S>>,
    Path(position): Path<u64>,
    Query(query): Query<TraceQuery>,
) -> Result<Json<Value>, Problem> {
    Ok(Json(trace_value(&rt, position, query.from).await?))
}

pub(crate) async fn trace_value<S: Store>(
    rt: &Shared<S>,
    position: u64,
    from: usize,
) -> Result<Value, Problem> {
    let unavailable = |e: triad_runtime::StoreError| {
        problem(
            StatusCode::SERVICE_UNAVAILABLE,
            "triad.store_unavailable",
            e.to_string(),
        )
    };
    let Some(focus) = log_at(rt.store(), position).await.map_err(unavailable)? else {
        let head = rt.store().log_head().await.unwrap_or(0);
        return Err(problem(
            StatusCode::NOT_FOUND,
            "triad.not_found",
            format!("no event at position {position}; the log ends at {head}"),
        ));
    };
    let mut ancestors = vec![focus.clone()];
    for _ in 0..64 {
        let Some(cause_id) = ancestors
            .last()
            .and_then(|record| record.meta.causation_id.clone())
        else {
            break;
        };
        match log_by_event(rt.store(), &cause_id)
            .await
            .map_err(unavailable)?
        {
            Some(cause) => ancestors.push(cause),
            None => break,
        }
    }
    ancestors.reverse();
    let root = ancestors[0].clone();
    let focus_id = focus.event_id.clone();
    // Depth first, oldest child first. A page is a slice of that walk, so the walk up to
    // `from` is repeated for a later page: fine for a dev tool, and no hard cap.
    let mut ordered: Vec<(LogRecord, usize)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut stack = vec![(root.clone(), 0_usize)];
    let mut walked = 0_usize;
    let mut more = false;
    while let Some((record, depth)) = stack.pop() {
        if !seen.insert(record.event_id.clone()) {
            continue;
        }
        if ordered.len() >= TRACE_PAGE {
            more = true;
            break;
        }
        walked += 1;
        let id = record.event_id.clone();
        if walked > from {
            ordered.push((record, depth));
        }
        let mut children = log_caused_by(rt.store(), &id).await.map_err(unavailable)?;
        children.sort_by_key(|child| child.position);
        stack.extend(children.into_iter().rev().map(|child| (child, depth + 1)));
    }
    let catalog = rt.catalog();
    let events: Vec<Value> = ordered
        .iter()
        .map(|(record, depth)| annotate(catalog, record, *depth, record.event_id == focus_id))
        .collect();
    Ok(json!({
        "position": position,
        "root": root.position,
        "complete": root.meta.causation_id.is_none(),
        "from": from,
        "next": more.then_some(from + ordered.len()),
        "truncated": more,
        "events": events,
    }))
}

pub(crate) async fn log_at<S: Store>(
    store: &S,
    position: u64,
) -> Result<Option<LogRecord>, triad_runtime::StoreError> {
    if position == 0 {
        return Ok(None);
    }
    let rows = store
        .read_filtered(&triad_runtime::LogFilter {
            after_position: position - 1,
            before_position: Some(position + 1),
            limit: 5,
            ..triad_runtime::LogFilter::default()
        })
        .await?;
    Ok(rows.into_iter().find(|record| record.position == position))
}

pub(crate) async fn log_by_event<S: Store>(
    store: &S,
    event_id: &str,
) -> Result<Option<LogRecord>, triad_runtime::StoreError> {
    let rows = store
        .read_filtered(&triad_runtime::LogFilter {
            event_id: Some(event_id.to_owned()),
            limit: 1,
            ..triad_runtime::LogFilter::default()
        })
        .await?;
    Ok(rows.into_iter().next())
}

/// Every event caused by `event_id`, oldest first, read in pages (no cap).
pub(crate) async fn log_caused_by<S: Store>(
    store: &S,
    event_id: &str,
) -> Result<Vec<LogRecord>, triad_runtime::StoreError> {
    let mut filter = triad_runtime::LogFilter {
        causation_id: Some(event_id.to_owned()),
        limit: triad_runtime::PAGE_CAP,
        ..triad_runtime::LogFilter::default()
    };
    let mut out = Vec::new();
    loop {
        let page = store.read_filtered(&filter).await?;
        let full = page.len() == filter.limit as usize;
        let Some(last) = page.last().map(|record| record.position) else {
            return Ok(out);
        };
        out.extend(page);
        if !full {
            return Ok(out);
        }
        filter.after_position = last;
    }
}

fn annotate(catalog: &Catalog, record: &LogRecord, depth: usize, focus: bool) -> Value {
    let mut body = log_record(record);
    let read_name = format!("{}.{}", record.aggregate, record.event_type);
    let projections: Vec<_> = catalog
        .projections
        .iter()
        .filter(|projection| projection.reads.contains(&read_name))
        .collect();
    let queries: Vec<Value> = catalog
        .queries
        .iter()
        .filter(|query| projections.iter().any(|p| p.name == query.projection))
        .map(|query| {
            json!({ "name": query.name, "route": query.route, "live": query.live, "projection": query.projection })
        })
        .collect();
    let commands: Vec<String> = catalog
        .aggregate(&record.aggregate)
        .map(|model| {
            model
                .commands
                .iter()
                .filter(|command| command.emits.contains(&record.event_type))
                .map(|command| format!("{}.{}", model.name, command.name))
                .collect()
        })
        .unwrap_or_default();
    if let Value::Object(map) = &mut body {
        map.insert("depth".into(), json!(depth));
        map.insert("focus".into(), json!(focus));
        map.insert("commands".into(), json!(commands));
        map.insert(
            "process".into(),
            json!(
                record
                    .meta
                    .actor
                    .as_deref()
                    .and_then(|actor| actor.strip_prefix("process:"))
            ),
        );
        map.insert(
            "projections".into(),
            json!(projections
                .iter()
                .map(|projection| json!({ "name": projection.name, "lifecycle": projection.lifecycle }))
                .collect::<Vec<_>>()),
        );
        map.insert("queries".into(), json!(queries));
    }
    body
}

async fn projections<S: Store + 'static>(
    State(rt): State<Shared<S>>,
) -> Result<Json<Value>, Problem> {
    if !rt.store().projections_enabled() {
        return Ok(Json(json!([])));
    }
    let head = rt.store().log_head().await.unwrap_or(0);
    let metas = rt.store().projection_statuses().await.map_err(|error| {
        problem(
            StatusCode::SERVICE_UNAVAILABLE,
            "triad.store_unavailable",
            error.to_string(),
        )
    })?;
    let mut body = Vec::new();
    for meta in &metas {
        let aside = rt
            .store()
            .projection_aside(&meta.name, meta.version)
            .await
            .unwrap_or_default();
        let code = rt
            .catalog()
            .projections
            .iter()
            .find(|projection| projection.name == meta.name)
            .map(|projection| projection.version);
        let named: Vec<_> = metas
            .iter()
            .filter(|other| other.name == meta.name)
            .cloned()
            .collect();
        let stale_versions = code
            .map(|version| triad_runtime::older_versions(version, &named))
            .unwrap_or_default();
        body.push(json!({
            "name": meta.name,
            "version": meta.version,
            "active": meta.active,
            "position": meta.position,
            "head": head,
            "lag": head.saturating_sub(meta.position),
            "holder": meta.holder,
            "storage": meta.storage,
            "stale_versions": stale_versions,
            "set_aside": aside.iter().filter(|event| event.status != triad_runtime::AsideStatus::Dropped).map(|event| json!({
                "position": event.position,
                "stream_id": event.stream_id,
                "event_type": event.event_type,
                "status": event.status.as_str(),
                "message": event.message,
            })).collect::<Vec<_>>(),
        }));
    }
    Ok(Json(Value::Array(body)))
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
    // Version comes from one indexed read, not from replaying the stream. The timeline is the
    // filtered log, so a long stream is not loaded twice.
    let (records, truncated) = stream_records(&rt, &aggregate, &id)
        .await
        .map_err(store_error)?;
    // `read_filtered` notes an open hole while it drops rows past it. Sample the wait after
    // that read. Sampling first leaves the request that discovers the hole with
    // `waiting_at: null` and a short timeline.
    let (waiting_at, waiting_ms) = match rt.store().gap_wait() {
        Some((position, waited)) => (
            Some(position),
            Some(u64::try_from(waited.as_millis()).unwrap_or(u64::MAX)),
        ),
        None => (None, None),
    };
    let body = match model.persistence {
        Persistence::EventSourced => {
            let version = rt
                .store()
                .stream_version(&aggregate, &id)
                .await
                .map_err(store_error)?;
            json!({
                "aggregate": aggregate,
                "id": id,
                "persistence": "event_sourced",
                "version": version,
                "events": records.iter().map(stored_event).collect::<Vec<_>>(),
                "records": records.iter().map(log_record).collect::<Vec<_>>(),
                "truncated": truncated,
                "waiting_at": waiting_at,
                "waiting_ms": waiting_ms,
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
                "records": records.iter().map(log_record).collect::<Vec<_>>(),
                "truncated": truncated,
                "waiting_at": waiting_at,
                "waiting_ms": waiting_ms,
            })
        }
    };
    Ok(Json(body))
}

/// Time travel: the state of one stream after its first `version` events, from a replay.
async fn state_at<S: Store + 'static>(
    State(rt): State<Shared<S>>,
    Path((aggregate, id, version)): Path<(String, String, u64)>,
) -> Result<Json<Value>, Problem> {
    Ok(Json(state_at_value(&rt, &aggregate, &id, version).await?))
}

pub(crate) async fn state_at_value<S: Store>(
    rt: &Shared<S>,
    aggregate: &str,
    id: &str,
    version: u64,
) -> Result<Value, Problem> {
    let at = rt
        .state_at(aggregate, id, version)
        .await
        .map_err(|error| match error {
            triad_runtime::StateAtError::Unregistered(_) => {
                problem(StatusCode::NOT_FOUND, "triad.not_found", error.to_string())
            }
            triad_runtime::StateAtError::Store(_) => problem(
                StatusCode::SERVICE_UNAVAILABLE,
                "triad.store_unavailable",
                error.to_string(),
            ),
            _ => problem(
                StatusCode::INTERNAL_SERVER_ERROR,
                "triad.corrupt",
                error.to_string(),
            ),
        })?;
    Ok(json!({
        "aggregate": aggregate,
        "id": id,
        "version": at.version,
        "head": at.head,
        "state": at.state,
        "event": at.event.map(|event| json!({
            "version": event.version,
            "event_id": event.event_id,
            "event_type": event.event_type,
            "schema_version": event.schema_version,
            "payload": event.payload,
            "meta": meta(&event.meta),
        })),
    }))
}

/// The most streams of one aggregate the dashboard lists. A dev database is small; past this
/// the list says it is cut short.
const STREAMS_MAX: usize = 10_000;

/// The most log records the dashboard reads for one stream's timeline.
const STREAM_RECORDS_MAX: usize = 5_000;

/// One stream's records in the global log, oldest first, and whether the cap cut them.
///
/// A short page ends the read. `read_filtered` already drops rows past an open hole, so that
/// short page is not "the stream is finished": the handler reports [`Store::gap_wait`].
async fn stream_records<S: Store + 'static>(
    rt: &Shared<S>,
    aggregate: &str,
    id: &str,
) -> Result<(Vec<LogRecord>, bool), triad_runtime::StoreError> {
    let mut filter = triad_runtime::LogFilter {
        limit: triad_runtime::PAGE_CAP,
        aggregate: Some(aggregate.to_owned()),
        stream_id: Some(id.to_owned()),
        ..triad_runtime::LogFilter::default()
    };
    let mut out = Vec::new();
    loop {
        let page = rt.store().read_filtered(&filter).await?;
        let full = page.len() == filter.limit as usize;
        let Some(last) = page.last().map(|record| record.position) else {
            return Ok((out, false));
        };
        let room = STREAM_RECORDS_MAX.saturating_sub(out.len());
        let take = page.len().min(room);
        out.extend(page.iter().take(take).cloned());
        if out.len() >= STREAM_RECORDS_MAX {
            let truncated = if take < page.len() {
                true
            } else if full {
                let probe = triad_runtime::LogFilter {
                    after_position: last,
                    limit: 1,
                    aggregate: filter.aggregate.clone(),
                    stream_id: filter.stream_id.clone(),
                    ..triad_runtime::LogFilter::default()
                };
                !rt.store().read_filtered(&probe).await?.is_empty()
            } else {
                false
            };
            return Ok((out, truncated));
        }
        if !full {
            return Ok((out, false));
        }
        filter.after_position = last;
    }
}

/// Every aggregate the model declares, with the streams it owns in this store: id, version,
/// last event, when it was recorded and its log position, from `Store::list_streams`.
async fn streams<S: Store + 'static>(State(rt): State<Shared<S>>) -> Result<Json<Value>, Problem> {
    let unavailable = |error: triad_runtime::StoreError| {
        problem(
            StatusCode::SERVICE_UNAVAILABLE,
            "triad.store_unavailable",
            error.to_string(),
        )
    };
    let mut head = 0;
    let mut aggregates = Vec::new();
    for model in &rt.catalog().aggregates {
        let mut query = triad_runtime::StreamQuery::new(model.name.clone());
        query.limit = triad_runtime::PAGE_CAP;
        let mut owned = Vec::new();
        let mut truncated = false;
        loop {
            let page = rt.store().list_streams(&query).await.map_err(unavailable)?;
            let full = page.len() == query.limit as usize;
            let Some(last) = page.last().map(|stream| stream.id.clone()) else {
                break;
            };
            owned.extend(page);
            if !full {
                break;
            }
            if owned.len() >= STREAMS_MAX {
                truncated = owned.len() > STREAMS_MAX
                    || !rt
                        .store()
                        .list_streams(&triad_runtime::StreamQuery {
                            after_id: last,
                            limit: 1,
                            ..query.clone()
                        })
                        .await
                        .map_err(unavailable)?
                        .is_empty();
                owned.truncate(STREAMS_MAX);
                break;
            }
            query.after_id = last;
        }
        head = owned
            .iter()
            .map(|stream| stream.position)
            .fold(head, u64::max);
        aggregates.push(json!({
            "name": model.name,
            "doc": model.doc,
            "persistence": model.persistence,
            "truncated": truncated,
            "streams": owned.iter().map(|stream| json!({
                "id": stream.id,
                "version": stream.version,
                "last_event": stream.last_event,
                "updated_at_ms": stream.updated_at_ms,
                "position": stream.position,
            })).collect::<Vec<_>>(),
        }));
    }
    Ok(Json(json!({
        "head": head,
        "limit": STREAMS_MAX,
        "aggregates": aggregates,
    })))
}

/// The rows of a projection's active version (or `?version=`), sorted by key.
async fn projection_rows<S: Store + 'static>(
    State(rt): State<Shared<S>>,
    Path(name): Path<String>,
    Query(query): Query<RowsQuery>,
) -> Result<Json<Value>, Problem> {
    let unavailable = |error: triad_runtime::StoreError| {
        problem(
            StatusCode::SERVICE_UNAVAILABLE,
            "triad.store_unavailable",
            error.to_string(),
        )
    };
    if !rt.store().projections_enabled() {
        return Err(problem(
            StatusCode::NOT_FOUND,
            "triad.not_found",
            "this store keeps no projections",
        ));
    }
    let metas = rt
        .store()
        .projection_statuses()
        .await
        .map_err(unavailable)?;
    let meta = metas
        .iter()
        .filter(|meta| meta.name == name)
        .find(|meta| {
            query
                .version
                .map_or(meta.active, |version| meta.version == version)
        })
        .ok_or_else(|| {
            problem(
                StatusCode::NOT_FOUND,
                "triad.not_found",
                format!("no stored version of projection `{name}`"),
            )
        })?;
    let limit = triad_runtime::page_limit(query.limit.unwrap_or(0));
    let rows = rt
        .store()
        .projection_rows_page(&triad_runtime::ProjectionRowsQuery {
            name: meta.name.clone(),
            version: meta.version,
            table: meta.storage.strip_prefix("table:").map(str::to_owned),
            search: query.q.unwrap_or_default(),
            after_key: query.after.unwrap_or_default(),
            limit,
        })
        .await
        .map_err(unavailable)?;
    // A full page may have more after it; the browser asks again from its last key.
    let next_after = (rows.len() == limit as usize)
        .then(|| rows.last().map(|(key, _)| key.clone()))
        .flatten();
    Ok(Json(json!({
        "name": meta.name,
        "version": meta.version,
        "position": meta.position,
        "rows": rows.iter().map(|(key, row)| json!({ "key": key, "row": row })).collect::<Vec<_>>(),
        "next_after": next_after,
    })))
}

/// `?version=&after=&q=&limit=` for a page of projection rows, in key order.
#[derive(Deserialize)]
struct RowsQuery {
    version: Option<u32>,
    after: Option<String>,
    q: Option<String>,
    limit: Option<u32>,
}

#[derive(Deserialize)]
struct LogQuery {
    after: Option<u64>,
    limit: Option<u32>,
    /// Only events stored with this correlation id, looked up in the store, not the page.
    correlation: Option<String>,
    /// Only events caused by this event id.
    causation: Option<String>,
}

async fn log<S: Store + 'static>(
    State(rt): State<Shared<S>>,
    Query(query): Query<LogQuery>,
) -> impl IntoResponse {
    let limit = query.limit.unwrap_or(50).clamp(1, 500);
    let after = query.after.unwrap_or(0);
    let correlation = query.correlation.filter(|id| !id.is_empty());
    let causation = query.causation.filter(|id| !id.is_empty());
    let read = if correlation.is_some() || causation.is_some() {
        rt.store()
            .read_filtered(&triad_runtime::LogFilter {
                after_position: after,
                limit,
                correlation_id: correlation,
                causation_id: causation,
                ..triad_runtime::LogFilter::default()
            })
            .await
    } else {
        rt.store().read_all(after, limit).await
    };
    match read {
        Ok(records) => {
            let position = records
                .last()
                .map(|record| record.position)
                .unwrap_or(after);
            let head = match rt.store().log_head().await {
                Ok(head) => head,
                Err(e) => {
                    return Err(problem(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "triad.store_unavailable",
                        e.to_string(),
                    ));
                }
            };
            // `lag` is how far this reader is behind the log, the same number a projection
            // reports. `waiting_at` is set when the next position is missing and an open
            // transaction might still fill it. `waiting_ms` is how long this process has
            // been stopped on that hole.
            let (waiting_at, waiting_ms) = match rt.store().gap_wait() {
                Some((waiting_at, waited)) => (
                    Some(waiting_at),
                    Some(u64::try_from(waited.as_millis()).unwrap_or(u64::MAX)),
                ),
                None => (None, None),
            };
            Ok(Json(json!({
                "records": records.iter().map(log_record).collect::<Vec<_>>(),
                "head": head,
                "position": position,
                "lag": head.saturating_sub(position),
                // A full page may have more after it: ask again with `after=next`.
                "next": (records.len() == limit as usize).then_some(position),
                "waiting_at": waiting_at,
                "waiting_ms": waiting_ms,
            })))
        }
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

/// The `events` array on a stream page. Same stored payload as the log; the version is the
/// stream version. Built from the paged log so the handler does not also call `load_enriched`.
fn stored_event(record: &LogRecord) -> Value {
    json!({
        "version": record.stream_version,
        "event_id": record.event_id,
        "event_type": record.event_type,
        "schema_version": record.schema_version,
        "payload": record.payload,
        "meta": meta(&record.meta),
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
        "recorded_at_ms": record.recorded_at_ms,
    })
}
