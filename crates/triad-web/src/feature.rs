//! A feature is one aggregate's slice of the UI: its view, its page and its command forms.
//! A [`WebApp`] mounts features and serves them with assets, security headers and live updates.

use std::marker::PhantomData;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use maud::{Markup, html};
use triad_core::catalog::Catalog;
use triad_core::{Aggregate, Ctx};
use triad_http::Shared;
use triad_runtime::{ExecError, ExecuteOptions, RetryPolicy, Store};

use crate::Shutdown;
use crate::forms::{
    FormProblem, IDEMPOTENCY_FIELD, check_forms, decode_command, dev_note, form_dom_id, key_input,
    path_segment,
};
use crate::live::{Hub, Render};
use crate::sse::{Mode, PatchElements, patch_elements};

/// What a view gets: the aggregate's id, its current state and version.
#[derive(Debug)]
pub struct View<'a, A: Aggregate> {
    /// The aggregate instance being shown.
    pub id: &'a A::Id,
    /// Its current state (`A::initial()` before the first command).
    pub state: &'a A,
    /// Its version (0 before the first command).
    pub version: u64,
}

/// Why a request was refused by [`Feature::authorize`]. The message is shown to the user.
#[derive(Clone, Debug)]
pub struct Denied {
    /// The status for page requests (live and command requests always answer 200 so Datastar
    /// applies the message).
    pub status: StatusCode,
    /// Shown to the user.
    pub message: String,
}

impl Denied {
    /// 401: the user must sign in.
    #[must_use]
    pub fn unauthenticated(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            message: message.into(),
        }
    }

    /// 403: signed in, but not allowed.
    #[must_use]
    pub fn forbidden(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            message: message.into(),
        }
    }
}

type ViewFn<A> = Arc<dyn Fn(View<'_, A>) -> Markup + Send + Sync>;
type PageFn<A> = Arc<dyn Fn(View<'_, A>, Markup) -> Markup + Send + Sync>;
type AuthorizeFn = Arc<dyn Fn(&HeaderMap) -> Result<Ctx, Denied> + Send + Sync>;
type MapIdFn<A> = Arc<dyn Fn(&Ctx, &str) -> Result<<A as Aggregate>::Id, Denied> + Send + Sync>;

/// One aggregate's UI: a view of its state (with the forms that send its commands), the page
/// around it, and who may see it. Mount it with [`WebApp::feature`].
///
/// Routes, with `base` defaulting to the aggregate's plural (`Account` → `/accounts`):
///
/// | Route | What it does |
/// |---|---|
/// | `GET {base}/{id}` | The page, with the view rendered and kept live |
/// | `GET {base}/{id}/live` | SSE: the view again whenever the aggregate changes |
/// | `POST {base}/{id}/commands/{Variant}` | A form: decode, run the command, patch the page |
pub struct Feature<A: Aggregate, S> {
    base: String,
    view: ViewFn<A>,
    page: Option<PageFn<A>>,
    authorize: AuthorizeFn,
    map_id: MapIdFn<A>,
    examples: Vec<(String, A)>,
    _store: PhantomData<fn() -> S>,
}

impl<A: Aggregate, S: Store + 'static> Feature<A, S> {
    /// A feature whose view is `view`. The view is wrapped in an element with
    /// [`view_id`](crate::view_id), so live updates and form results morph it in place.
    pub fn new<F>(view: F) -> Self
    where
        F: Fn(View<'_, A>) -> Markup + Send + Sync + 'static,
    {
        Self {
            base: triad_core::openapi::default_base_path(A::NAME),
            view: Arc::new(view),
            page: None,
            authorize: Arc::new(|headers| Ok(triad_http::request_ctx(headers))),
            map_id: Arc::new(|_, raw| {
                raw.parse::<A::Id>().map_err(|e| Denied {
                    status: StatusCode::NOT_FOUND,
                    message: format!("No {} with id `{raw}`: {e}", A::NAME),
                })
            }),
            examples: Vec::new(),
            _store: PhantomData,
        }
    }

    /// Mounts the feature under another path. Forms must then use
    /// [`CommandForm::at`](crate::CommandForm::at) with the same path.
    #[must_use]
    pub fn at(mut self, base: &str) -> Self {
        base.trim_end_matches('/').clone_into(&mut self.base);
        self
    }

    /// The page around the live view. The default is a heading and the view.
    #[must_use]
    pub fn page<F>(mut self, page: F) -> Self
    where
        F: Fn(View<'_, A>, Markup) -> Markup + Send + Sync + 'static,
    {
        self.page = Some(Arc::new(page));
        self
    }

    /// Builds the [`Ctx`] for a request, or refuses it. The default uses the unauthenticated
    /// `x-actor` header (as `triad-http` does); replace it with your session or auth layer.
    #[must_use]
    pub fn authorize<F>(mut self, authorize: F) -> Self
    where
        F: Fn(&HeaderMap) -> Result<Ctx, Denied> + Send + Sync + 'static,
    {
        self.authorize = Arc::new(authorize);
        self
    }

    /// Replaces id parsing; `ctx` is what [`authorize`](Self::authorize) returned, so an id can
    /// be scoped to the signed-in tenant.
    #[must_use]
    pub fn map_id<F>(mut self, map_id: F) -> Self
    where
        F: Fn(&Ctx, &str) -> Result<A::Id, Denied> + Send + Sync + 'static,
    {
        self.map_id = Arc::new(map_id);
        self
    }

    /// A state the form check renders the view in. Add one per screen that shows different
    /// forms (for example a new account and an open one).
    #[must_use]
    pub fn example(mut self, id: &str, state: A) -> Self {
        self.examples.push((id.to_owned(), state));
        self
    }

    fn render(view: &ViewFn<A>, id: &A::Id, state: &A, version: u64) -> Markup {
        let markup = view(View { id, state, version });
        html! {
            div id=(crate::view_id::<A>(id)) class="triad-view" data-version=(version) { (markup) }
        }
    }

    fn mount(self, hub: Arc<Hub<S>>, shutdown: Shutdown) -> (Router<Shared<S>>, Check) {
        let shared = Arc::new(Mounted {
            base: self.base.clone(),
            view: self.view,
            page: self.page,
            authorize: self.authorize,
            map_id: self.map_id,
            hub,
            shutdown,
        });
        let router = Router::new()
            .route(
                &format!("{}/{{id}}", self.base),
                get({
                    let m = Arc::clone(&shared);
                    move |state, path, headers| page_route(m, state, path, headers)
                }),
            )
            .route(
                &format!("{}/{{id}}/live", self.base),
                get({
                    let m = Arc::clone(&shared);
                    move |state, path, headers| live_route(m, state, path, headers)
                }),
            )
            .route(
                &format!("{}/{{id}}/commands/{{variant}}", self.base),
                post({
                    let m = Arc::clone(&shared);
                    move |state, path, headers, body| command_route(m, state, path, headers, body)
                }),
            );
        let view = Arc::clone(&shared.view);
        let examples = self.examples;
        let check: Check = Box::new(move |catalog: &Catalog| {
            let mut problems = Vec::new();
            if examples.is_empty() {
                let id = example_id::<A>();
                if let Some(id) = id {
                    let html = Self::render(&view, &id, &A::initial(), 0).into_string();
                    problems.extend(check_forms(
                        catalog,
                        &format!("{} (initial)", A::NAME),
                        &html,
                    ));
                }
            }
            for (raw, state) in &examples {
                match raw.parse::<A::Id>() {
                    Ok(id) => {
                        let html = Self::render(&view, &id, state, 1).into_string();
                        problems.extend(check_forms(
                            catalog,
                            &format!("{} example `{raw}`", A::NAME),
                            &html,
                        ));
                    }
                    Err(error) => problems.push(FormProblem {
                        source: format!("{} example `{raw}`", A::NAME),
                        command: String::new(),
                        message: format!("the example id does not parse: {error}"),
                    }),
                }
            }
            problems
        });
        (router, check)
    }
}

fn example_id<A: Aggregate>() -> Option<A::Id> {
    ["example", "1", "00000000-0000-0000-0000-000000000000"]
        .iter()
        .find_map(|raw| raw.parse().ok())
}

type Check = Box<dyn Fn(&Catalog) -> Vec<FormProblem> + Send + Sync>;

struct Mounted<A: Aggregate, S> {
    base: String,
    view: ViewFn<A>,
    page: Option<PageFn<A>>,
    authorize: AuthorizeFn,
    map_id: MapIdFn<A>,
    hub: Arc<Hub<S>>,
    shutdown: Shutdown,
}

impl<A: Aggregate, S: Store + 'static> Mounted<A, S> {
    fn live_url(&self, id: &A::Id) -> String {
        format!("{}/{}/live", self.base, path_segment(&id.to_string()))
    }

    fn identify(&self, headers: &HeaderMap, raw: &str) -> Result<(Ctx, A::Id), Denied> {
        let mut ctx = (self.authorize)(headers)?;
        let id = (self.map_id)(&ctx, raw)?;
        ctx.aggregate_id = Some(id.to_string());
        Ok((ctx, id))
    }
}

async fn page_route<A: Aggregate, S: Store + 'static>(
    m: Arc<Mounted<A, S>>,
    State(runtime): State<Shared<S>>,
    Path(raw): Path<String>,
    headers: HeaderMap,
) -> Response {
    let (_ctx, id) = match m.identify(&headers, &raw) {
        Ok(found) => found,
        Err(denied) => return error_page(denied.status, &denied.message, ""),
    };
    let loaded = match runtime.load::<A>(&id).await {
        Ok(loaded) => loaded,
        Err(error) => {
            let trace_id = request_trace_id(&headers);
            tracing::error!(
                aggregate = A::NAME,
                %id,
                code = error.code(),
                %error,
                %trace_id,
                "page load failed"
            );
            return with_trace(
                error_page(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "This page could not be loaded. Try again shortly.",
                    &format!("{error} ({trace_id})"),
                ),
                &trace_id,
            );
        }
    };
    let view = Feature::<A, S>::render(&m.view, &id, &loaded.state, loaded.version);
    let live = html! { div class="triad-live" data-init=(format!("@get('{}')", m.live_url(&id))) { (view) } };
    let body = match &m.page {
        Some(page) => page(
            View {
                id: &id,
                state: &loaded.state,
                version: loaded.version,
            },
            live,
        ),
        None => html! { main { h1 { (A::NAME) " " (id) } (live) } },
    };
    let title = format!("{} {id}", A::NAME);
    crate::page(&title, body).into_response()
}

async fn live_route<A: Aggregate, S: Store + 'static>(
    m: Arc<Mounted<A, S>>,
    State(runtime): State<Shared<S>>,
    Path(raw): Path<String>,
    headers: HeaderMap,
) -> Response {
    let (_ctx, id) = match m.identify(&headers, &raw) {
        Ok(found) => found,
        Err(denied) => return (denied.status, denied.message).into_response(),
    };
    let render: Render = {
        let runtime = Arc::clone(&runtime);
        let view = Arc::clone(&m.view);
        let id = id.clone();
        Arc::new(move || {
            let runtime = Arc::clone(&runtime);
            let view = Arc::clone(&view);
            let id = id.clone();
            Box::pin(async move {
                match runtime.load::<A>(&id).await {
                    Ok(loaded) => Some(patch_elements(
                        &Feature::<A, S>::render(&view, &id, &loaded.state, loaded.version)
                            .into_string(),
                    )),
                    Err(error) => {
                        tracing::warn!(aggregate = A::NAME, %id, %error, "live view render failed");
                        None
                    }
                }
            })
        })
    };
    m.hub.start().await;
    let (entry, new) = m.hub.watch(A::NAME, id.to_string(), render);
    if new && !entry.refresh().await {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    crate::live::stream(entry, &headers, m.shutdown.subscribe())
}

async fn command_route<A: Aggregate, S: Store + 'static>(
    m: Arc<Mounted<A, S>>,
    State(runtime): State<Shared<S>>,
    Path((raw, variant)): Path<(String, String)>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let trace_id = request_trace_id(&headers);
    let fallback_form_id = form_dom_id(A::NAME, &raw, &variant);
    let (mut ctx, id) = match m.identify(&headers, &raw) {
        Ok(found) => found,
        Err(denied) => {
            return traced(
                &[form_error(&fallback_form_id, &denied.message, "")],
                &trace_id,
            );
        }
    };
    if ctx.correlation_id.is_none() {
        ctx = ctx.with_correlation_id(trace_id.clone());
    }
    let form_id = form_dom_id(A::NAME, &id.to_string(), &variant);
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if content_type.starts_with("multipart/") {
        return sse(&[form_error(
            &form_id,
            GENERIC_FORM_ERROR,
            "the form was sent as multipart/form-data; remove enctype so Datastar sends \
             application/x-www-form-urlencoded",
        )]);
    }
    let pairs: Vec<(String, String)> = match serde_urlencoded::from_bytes(&body) {
        Ok(pairs) => pairs,
        Err(error) => {
            return sse(&[form_error(
                &form_id,
                GENERIC_FORM_ERROR,
                &format!("the body is not a form: {error}"),
            )]);
        }
    };
    let key = pairs
        .iter()
        .find(|(name, _)| name == IDEMPOTENCY_FIELD)
        .map(|(_, value)| value.clone());
    let Some(model) = runtime.catalog().aggregate(A::NAME) else {
        return sse(&[form_error(
            &form_id,
            GENERIC_FORM_ERROR,
            &format!("{} is not registered", A::NAME),
        )]);
    };
    let command = decode_command(model, &variant, &pairs).and_then(|value| {
        serde_json::from_value::<A::Command>(value).map_err(|error| crate::forms::FormError {
            detail: format!("{}.{variant}: {error}", A::NAME),
        })
    });
    let command = match command {
        Ok(command) => command,
        Err(error) => {
            tracing::warn!(aggregate = A::NAME, %id, variant, detail = %error, "form did not decode");
            return sse(&[form_error(&form_id, GENERIC_FORM_ERROR, &error.detail)]);
        }
    };
    let options = ExecuteOptions {
        expected_version: None,
        retry: Some(RetryPolicy::default()),
        idempotency_key: key.map(|k| format!("web:{}:{id}:{k}", A::NAME)),
    };
    match runtime
        .execute_with::<A>(&id, &command, &ctx, options)
        .await
    {
        Ok(done) => {
            // Replace (not morph) so the submitted form's inputs clear and it gets a new key.
            let view =
                Feature::<A, S>::render(&m.view, &id, &done.state, done.version).into_string();
            sse(&[PatchElements::new(&view).mode(Mode::Replace).to_event()])
        }
        Err(ExecError::Domain(error)) => {
            let hint = model
                .errors
                .iter()
                .find(|d| d.code == triad_core::DomainError::code(&error))
                .map(|d| d.hint.clone())
                .unwrap_or_default();
            let code = triad_core::DomainError::code(&error);
            let dev = if hint.is_empty() {
                code.to_owned()
            } else {
                format!("{code}: {hint}")
            };
            sse(&[form_error(&form_id, &error.to_string(), &dev)])
        }
        Err(ExecError::Conflict) => {
            // The retries lost. Show the state that was saved. That discards what the user
            // just typed. If this command's form is no longer on that screen, the message
            // goes on the view; a patch aimed at the old form would have nowhere to land.
            let mut events = Vec::new();
            if let Ok(loaded) = runtime.load::<A>(&id).await {
                let mut view = Feature::<A, S>::render(&m.view, &id, &loaded.state, loaded.version)
                    .into_string();
                let form_here = view.contains(&format!("id=\"{form_id}\""));
                if !form_here {
                    view = insert_notice(&view, CONFLICT_MESSAGE);
                }
                events.push(PatchElements::new(&view).mode(Mode::Replace).to_event());
                if form_here {
                    events.push(form_error(
                        &form_id,
                        CONFLICT_MESSAGE,
                        "triad.conflict after retries",
                    ));
                }
            } else {
                events.push(form_error(
                    &form_id,
                    CONFLICT_MESSAGE,
                    "triad.conflict after retries",
                ));
            }
            traced(&events, &trace_id)
        }
        Err(error) => {
            tracing::error!(
                aggregate = A::NAME,
                %id,
                code = error.code(),
                %error,
                %trace_id,
                "command failed"
            );
            traced(
                &[form_error(
                    &form_id,
                    "Something went wrong. Try again.",
                    &format!("{}: {error} ({trace_id})", error.code()),
                )],
                &trace_id,
            )
        }
    }
}

const GENERIC_FORM_ERROR: &str = "This form could not be sent. Reload the page and try again.";

const CONFLICT_MESSAGE: &str =
    "Someone changed this at the same moment. Check the values and send it again.";

/// `x-request-id` when the caller sent one, otherwise a fresh id.
///
/// At most 128 visible ASCII characters. Control characters are dropped, so a header cannot
/// break the log line or the response.
fn request_trace_id(headers: &HeaderMap) -> String {
    let raw = headers
        .get("x-request-id")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_graphic() || *c == ' ')
        .take(128)
        .collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        uuid::Uuid::now_v7().to_string()
    } else {
        cleaned.to_owned()
    }
}

/// Puts `message` inside the view element, for a conflict whose form is no longer rendered.
fn insert_notice(view: &str, message: &str) -> String {
    let notice = html! {
        p class="triad-error" role="alert" { (message) }
    }
    .into_string();
    match view.find('>') {
        Some(end) => {
            let mut out = String::with_capacity(view.len() + notice.len());
            out.push_str(&view[..=end]);
            out.push_str(&notice);
            out.push_str(&view[end + 1..]);
            out
        }
        None => notice + view,
    }
}

/// Patches a form's error slot (and gives it a fresh idempotency key, so a corrected form is a
/// new command). `dev` is shown in debug builds only.
fn form_error(form_id: &str, message: &str, dev: &str) -> String {
    let error_id = format!("{form_id}-error");
    let slot = html! {
        p id=(error_id) class="triad-error" role="alert" aria-live="polite" {
            (message)
            @if !dev.is_empty() { (dev_note(dev)) }
        }
    };
    let mut events = patch_elements(&slot.into_string());
    events.push_str(&patch_elements(&key_input(form_id).into_string()));
    events
}

fn sse(events: &[String]) -> Response {
    traced(events, "")
}

fn traced(events: &[String], trace_id: &str) -> Response {
    with_trace(
        (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "text/event-stream"),
                (header::CACHE_CONTROL, "no-cache"),
            ],
            events.concat(),
        )
            .into_response(),
        trace_id,
    )
}

fn with_trace(mut response: Response, trace_id: &str) -> Response {
    if !trace_id.is_empty() {
        if let Ok(value) = HeaderValue::from_str(trace_id) {
            response.headers_mut().insert("x-request-id", value);
        }
    }
    response
}

fn error_page(status: StatusCode, message: &str, dev: &str) -> Response {
    let body = html! {
        main class="triad-error-page" {
            h1 { (status.as_u16()) " " (status.canonical_reason().unwrap_or("Error")) }
            p { (message) }
            @if !dev.is_empty() { (dev_note(dev)) }
        }
    };
    (
        status,
        crate::page(status.canonical_reason().unwrap_or("Error"), body),
    )
        .into_response()
}

/// Your server-rendered UI: features, assets, security headers and live updates in one router.
///
/// ```
/// use std::sync::Arc;
///
/// use bank::Account;
/// use triad_runtime::{MemoryStore, Runtime};
/// use triad_web::maud::html;
/// use triad_web::{Feature, WebApp};
///
/// let runtime = Arc::new(Runtime::new(&bank::app(), MemoryStore::new()));
/// let web = WebApp::new(runtime).feature(Feature::<Account, _>::new(|view| {
///     html! { p { "Balance: " (view.state.balance_cents) } }
/// }));
/// assert!(web.check_forms().is_empty());
/// let _router: axum::Router = web.build();
/// ```
pub struct WebApp<S> {
    runtime: Shared<S>,
    hub: Arc<Hub<S>>,
    router: Router<Shared<S>>,
    extra: Router,
    checks: Vec<Check>,
    mounted: Vec<(String, String)>,
    shutdown: Shutdown,
}

impl<S: Store + 'static> WebApp<S> {
    /// An app over the shared runtime (the same `Arc` you pass to `triad-http`, if any).
    pub fn new(runtime: Shared<S>) -> Self {
        let shutdown = Shutdown::new();
        let hub = Hub::new(Arc::clone(&runtime), shutdown.clone());
        Self {
            runtime,
            hub,
            router: Router::new(),
            extra: Router::new(),
            checks: Vec::new(),
            mounted: Vec::new(),
            shutdown,
        }
    }

    /// Mounts a feature.
    #[must_use]
    pub fn feature<A: Aggregate>(mut self, feature: Feature<A, S>) -> Self {
        self.mounted
            .push((A::NAME.to_owned(), feature.base.clone()));
        let (router, check) = feature.mount(Arc::clone(&self.hub), self.shutdown.clone());
        self.router = self.router.merge(router);
        self.checks.push(check);
        self
    }

    /// The app's stylesheet, served at a content-hashed URL that [`page`](crate::page) links.
    /// Usually `include_str!("../assets/app.css")`.
    #[must_use]
    pub fn stylesheet(self, css: &'static str) -> Self {
        crate::assets::set_stylesheet(css);
        self
    }

    /// Adds other routes (your index page, or a `triad-http` [`Api`](triad_http::Api) router).
    /// They get the same security headers.
    #[must_use]
    pub fn merge(mut self, router: Router) -> Self {
        self.extra = self.extra.merge(router);
        self
    }

    /// `(aggregate, base path)` for every mounted feature.
    #[must_use]
    pub fn mounted(&self) -> &[(String, String)] {
        &self.mounted
    }

    /// Renders every feature's view (in its [`example`](Feature::example) states) and checks
    /// each form against the catalog. Put this in a test: renaming a command field then fails
    /// the build's tests with the form that still uses the old name.
    #[must_use]
    pub fn check_forms(&self) -> Vec<FormProblem> {
        let catalog = self.runtime.catalog();
        self.checks
            .iter()
            .flat_map(|check| check(catalog))
            .collect()
    }

    /// [`check_forms`](Self::check_forms) as a test assertion: panics with one line per
    /// problem.
    ///
    /// ```ignore
    /// #[test]
    /// fn every_form_matches_the_model() {
    ///     my_app::web(runtime()).assert_forms();
    /// }
    /// ```
    #[track_caller]
    pub fn assert_forms(&self) {
        let problems = self.check_forms();
        if !problems.is_empty() {
            let lines: Vec<String> = problems.iter().map(|p| format!("  - {p}")).collect();
            panic!(
                "{} form(s) do not match the model:\n{}",
                problems.len(),
                lines.join("\n")
            );
        }
    }

    /// The signal live streams watch. Pass it to [`shutdown_signal`](crate::shutdown_signal)
    /// before [`build`](Self::build); both share this value, so either order works.
    ///
    /// ```
    /// use std::sync::Arc;
    ///
    /// use bank::Account;
    /// use triad_runtime::{MemoryStore, Runtime};
    /// use triad_web::maud::html;
    /// use triad_web::{Feature, WebApp};
    ///
    /// let runtime = Arc::new(Runtime::new(&bank::app(), MemoryStore::new()));
    /// let web = WebApp::new(runtime).feature(Feature::<Account, _>::new(|view| {
    ///     html! { p { (view.state.balance_cents) } }
    /// }));
    /// let shutdown = web.shutdown_handle();
    /// assert!(!shutdown.is_triggered());
    /// let _router: axum::Router = web.build();
    /// ```
    #[must_use]
    pub fn shutdown_handle(&self) -> Shutdown {
        self.shutdown.clone()
    }

    /// The router: features, `/_triad/web/*` assets, and (debug builds) auto-reload.
    pub fn build(self) -> Router {
        let assets = crate::assets::routes(self.shutdown.subscribe());
        self.router
            .with_state(self.runtime)
            .merge(self.extra)
            .merge(assets)
            .layer(axum::middleware::from_fn(crate::security::layer))
    }
}
