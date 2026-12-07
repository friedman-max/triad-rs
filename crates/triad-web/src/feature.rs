//! A feature is one aggregate's slice of the UI: its view, its page and its command forms.
//! A [`WebApp`] mounts features and serves them with assets, security headers and live updates.

use std::marker::PhantomData;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use maud::{Markup, html};
use serde_json::{Map, Value};
use triad_core::Lifecycle;
use triad_core::catalog::Catalog;
use triad_core::{Aggregate, Ctx};
use triad_http::{Problem, QueryRoute, Shared};
use triad_runtime::{ExecError, ExecuteOptions, QueryExecError, RetryPolicy, Store};

use crate::Shutdown;
use crate::forms::{
    FormProblem, IDEMPOTENCY_FIELD, check_forms, decode_command, dev_note, form_dom_id, key_input,
    path_segment,
};
use crate::live::{Hub, QueryHub, Render, WatchQuery};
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
    views: Vec<(&'static str, ViewFn<A>)>,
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
            views: Vec::new(),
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

    /// Another view of the same aggregate, for a different spot on a page: a cart's badge in
    /// the header as well as the cart itself. Its element id is
    /// [`named_view_id`](crate::named_view_id); embed it with [`live_view`](crate::live_view),
    /// which keeps it live at `GET {base}/{id}/live?view={name}`. A form that sends
    /// [`CommandForm::view`](crate::CommandForm::view) gets this view back as its result.
    #[must_use]
    pub fn view<F>(mut self, name: &'static str, view: F) -> Self
    where
        F: Fn(View<'_, A>) -> Markup + Send + Sync + 'static,
    {
        self.views.push((name, Arc::new(view)));
        self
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
        Self::render_as(view, "", id, state, version)
    }

    fn render_as(view: &ViewFn<A>, name: &str, id: &A::Id, state: &A, version: u64) -> Markup {
        let markup = view(View { id, state, version });
        html! {
            div id=(crate::named_view_id::<A>(id, name)) class="triad-view" data-version=(version) { (markup) }
        }
    }

    fn mount(self, hub: Arc<Hub<S>>, shutdown: Shutdown) -> (Router<Shared<S>>, Check, UiFn) {
        let shared = Arc::new(Mounted {
            base: self.base.clone(),
            view: self.view,
            views: self.views,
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
                    move |state, path, headers, uri| live_route(m, state, path, headers, uri)
                }),
            )
            .route(
                &format!("{}/{{id}}/commands/{{variant}}", self.base),
                post({
                    let m = Arc::clone(&shared);
                    move |state, path, headers, body| command_route(m, state, path, headers, body)
                }),
            );
        let mut every: Vec<(&'static str, ViewFn<A>)> = vec![("", Arc::clone(&shared.view))];
        every.extend(
            shared
                .views
                .iter()
                .map(|(name, view)| (*name, Arc::clone(view))),
        );
        let examples = self.examples;
        let ui = {
            let every = every.clone();
            let examples = examples.clone();
            let base = self.base.clone();
            Box::new(move || {
                let mut states: Vec<(A::Id, A, u64)> = examples
                    .iter()
                    .filter_map(|(raw, state)| raw.parse().ok().map(|id| (id, state.clone(), 1)))
                    .collect();
                if states.is_empty() {
                    states.extend(example_id::<A>().map(|id| (id, A::initial(), 0)));
                }
                let views = every
                    .iter()
                    .map(|(name, view)| {
                        let mut forms: Vec<String> = states
                            .iter()
                            .flat_map(|(id, state, version)| {
                                let html =
                                    Self::render_as(view, name, id, state, *version).into_string();
                                crate::forms::scan_forms(&html)
                                    .into_iter()
                                    .map(|form| form.command)
                            })
                            .collect();
                        forms.sort();
                        forms.dedup();
                        crate::ui::UiView {
                            name: (*name).to_owned(),
                            live: if name.is_empty() {
                                format!("{base}/{{id}}/live")
                            } else {
                                format!("{base}/{{id}}/live?view={name}")
                            },
                            forms,
                        }
                    })
                    .collect();
                crate::ui::UiFeature {
                    aggregate: A::NAME.to_owned(),
                    page: format!("{base}/{{id}}"),
                    commands: format!("{base}/{{id}}/commands/{{variant}}"),
                    views,
                }
            }) as UiFn
        };
        let check: Check = Box::new(move |catalog: &Catalog| {
            let mut problems = Vec::new();
            let render_all = |id: &A::Id, state: &A, version: u64| {
                every
                    .iter()
                    .map(|(name, view)| {
                        Self::render_as(view, name, id, state, version).into_string()
                    })
                    .collect::<String>()
            };
            if examples.is_empty() {
                let id = example_id::<A>();
                if let Some(id) = id {
                    let html = render_all(&id, &A::initial(), 0);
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
                        let html = render_all(&id, state, 1);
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
        (router, check, ui)
    }
}

fn example_id<A: Aggregate>() -> Option<A::Id> {
    ["example", "1", "00000000-0000-0000-0000-000000000000"]
        .iter()
        .find_map(|raw| raw.parse().ok())
}

type Check = Box<dyn Fn(&Catalog) -> Vec<FormProblem> + Send + Sync>;
type UiFn = Box<dyn Fn() -> crate::ui::UiFeature + Send + Sync>;

struct Mounted<A: Aggregate, S> {
    base: String,
    view: ViewFn<A>,
    views: Vec<(&'static str, ViewFn<A>)>,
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

    /// The view called `name` (`""` or unknown: `None` for unknown, the main view for `""`).
    fn pick(&self, name: &str) -> Option<(&'static str, ViewFn<A>)> {
        if name.is_empty() {
            return Some(("", Arc::clone(&self.view)));
        }
        self.views
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(n, view)| (*n, Arc::clone(view)))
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
    let live = crate::mux::region(&m.live_url(&id), view);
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
    uri: axum::http::Uri,
) -> Response {
    let (_ctx, id) = match m.identify(&headers, &raw) {
        Ok(found) => found,
        Err(denied) => return (denied.status, denied.message).into_response(),
    };
    let wanted = view_param(uri.query());
    let Some((name, view)) = m.pick(&wanted) else {
        return (
            StatusCode::NOT_FOUND,
            format!("{} has no view `{wanted}`", A::NAME),
        )
            .into_response();
    };
    let render: Render = {
        let runtime = Arc::clone(&runtime);
        let id = id.clone();
        Arc::new(move || {
            let runtime = Arc::clone(&runtime);
            let view = Arc::clone(&view);
            let id = id.clone();
            Box::pin(async move {
                match runtime.load::<A>(&id).await {
                    Ok(loaded) => Some(patch_elements(
                        &Feature::<A, S>::render_as(
                            &view,
                            name,
                            &id,
                            &loaded.state,
                            loaded.version,
                        )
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
    let (entry, new) = m.hub.watch(A::NAME, id.to_string(), name, render);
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
    let mut form_id = form_dom_id(A::NAME, &id.to_string(), &variant);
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
    let instance = pairs
        .iter()
        .find(|(name, _)| name == crate::forms::INSTANCE_FIELD)
        .map(|(_, value)| value.as_str());
    form_id = crate::forms::instance_dom_id(&form_id, instance);
    let wanted = pairs
        .iter()
        .find(|(name, _)| name == crate::forms::VIEW_FIELD)
        .map(|(_, value)| value.clone())
        .unwrap_or_default();
    let (view_name, result_view) = m.pick(&wanted).unwrap_or_else(|| ("", Arc::clone(&m.view)));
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
            let dev = format!(
                "{} · the form's fields must match `{}::{variant}`; {}",
                error.detail,
                model.rust_types.command,
                where_to_fix(model)
            );
            return sse(&[form_error(&form_id, GENERIC_FORM_ERROR, &dev)]);
        }
    };
    let expected_version = match pairs
        .iter()
        .find(|(name, _)| name == crate::forms::VERSION_FIELD)
        .map(|(_, value)| value.trim().parse::<u64>())
    {
        None => None,
        Some(Ok(version)) => Some(version),
        Some(Err(error)) => {
            return sse(&[form_error(
                &form_id,
                GENERIC_FORM_ERROR,
                &format!(
                    "`{}` is not a version: {error}",
                    crate::forms::VERSION_FIELD
                ),
            )]);
        }
    };
    // A form that names the version it was rendered at must not be retried onto a newer one:
    // that is the overwrite the version is there to stop.
    let options = ExecuteOptions {
        expected_version,
        retry: expected_version.is_none().then(RetryPolicy::default),
        idempotency_key: key.map(|k| format!("web:{}:{id}:{k}", A::NAME)),
    };
    match runtime
        .execute_with::<A>(&id, &command, &ctx, options)
        .await
    {
        Ok(done) => {
            // Replace (not morph) so the submitted form's inputs clear and it gets a new key.
            // A form outside the view it names keeps its inputs, so it gets a new key here.
            let view =
                Feature::<A, S>::render_as(&result_view, view_name, &id, &done.state, done.version)
                    .into_string();
            let mut events = vec![PatchElements::new(&view).mode(Mode::Replace).to_event()];
            if !view.contains(&format!("id=\"{form_id}\"")) {
                events.push(patch_elements(&key_input(&form_id).into_string()));
            }
            sse(&events)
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
                format!("{code} · {}", where_to_fix(model))
            } else {
                format!("{code}: {hint} · {}", where_to_fix(model))
            };
            sse(&[form_error(&form_id, &error.to_string(), &dev)])
        }
        Err(ExecError::Conflict) => {
            // The retries lost, or the form's version was gone. Show the state that was saved,
            // in the view the form asked for. That discards what the user just typed. If this
            // command's form is no longer on that screen, the message goes on the view; a
            // patch aimed at the old form would have nowhere to land.
            let mut events = Vec::new();
            let dev = if expected_version.is_some() {
                "triad.conflict: the aggregate changed since the form was rendered"
            } else {
                "triad.conflict after retries"
            };
            if let Ok(loaded) = runtime.load::<A>(&id).await {
                let mut view = Feature::<A, S>::render_as(
                    &result_view,
                    view_name,
                    &id,
                    &loaded.state,
                    loaded.version,
                )
                .into_string();
                let form_here = view.contains(&format!("id=\"{form_id}\""));
                if !form_here {
                    view = insert_notice(&view, CONFLICT_MESSAGE);
                }
                events.push(PatchElements::new(&view).mode(Mode::Replace).to_event());
                if form_here {
                    events.push(form_error(&form_id, CONFLICT_MESSAGE, dev));
                }
            } else {
                events.push(form_error(&form_id, CONFLICT_MESSAGE, dev));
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

/// The `view` parameter of a live URL's query string; `""` when absent.
fn view_param(query: Option<&str>) -> String {
    query
        .and_then(|q| serde_urlencoded::from_str::<Vec<(String, String)>>(q).ok())
        .and_then(|pairs| pairs.into_iter().find(|(k, _)| k == "view").map(|(_, v)| v))
        .unwrap_or_default()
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
/// Where a developer looks first, for a debug-build note: the aggregate's type and the line
/// that registers it (the catalog's `registered_at`).
fn where_to_fix(model: &triad_core::catalog::AggregateModel) -> String {
    format!(
        "rule in `{}`, registered at {}",
        model.rust_types.state, model.registered_at
    )
}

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
    query_hub: Arc<QueryHub<S>>,
    live: Vec<MountedLive<S>>,
    router: Router<Shared<S>>,
    extra: Router,
    checks: Vec<Check>,
    ui: Vec<UiFn>,
    mounted: Vec<(String, String)>,
    shutdown: Shutdown,
    assets: Vec<crate::assets::Asset>,
    #[cfg(debug_assertions)]
    gallery: Option<crate::gallery::Gallery>,
}

/// Renders one live query: the element id to patch, the parameters, and the JSON answer
/// (`None` when the query returns not found).
pub type QueryView = Arc<dyn Fn(String, Map<String, Value>, Option<Value>) -> Markup + Send + Sync>;

struct MountedLive<S> {
    route: QueryRoute<S>,
    view: Option<QueryView>,
}

impl<S: Store + 'static> WebApp<S> {
    /// An app over the shared runtime (the same `Arc` you pass to `triad-http`, if any).
    pub fn new(runtime: Shared<S>) -> Self {
        let shutdown = Shutdown::new();
        let hub = Hub::new(Arc::clone(&runtime), shutdown.clone());
        let query_hub = QueryHub::new(Arc::clone(&runtime), shutdown.clone());
        Self {
            runtime,
            hub,
            query_hub,
            live: Vec::new(),
            router: Router::new(),
            extra: Router::new(),
            checks: Vec::new(),
            ui: Vec::new(),
            mounted: Vec::new(),
            shutdown,
            assets: Vec::new(),
            #[cfg(debug_assertions)]
            gallery: None,
        }
    }

    /// Mounts `GET {route}/live` for one catalog query. A query marked `.live()` is not
    /// mounted until the app calls this. [`authorize`](QueryRoute::authorize) and
    /// [`scope`](QueryRoute::scope) run on every connection, before the subscription is keyed.
    ///
    /// The answer is JSON inside a `<pre>`. [`live_query_rendered`](Self::live_query_rendered)
    /// draws it instead.
    #[must_use]
    pub fn live_query(mut self, route: QueryRoute<S>) -> Self {
        self.live.push(MountedLive { route, view: None });
        self
    }

    /// [`live_query`](Self::live_query) with a view. The closure receives the element id, the
    /// parameters after scope, and the JSON answer (`None` when the query returns not found).
    #[must_use]
    pub fn live_query_rendered<F>(mut self, route: QueryRoute<S>, render: F) -> Self
    where
        F: Fn(String, Map<String, Value>, Option<Value>) -> Markup + Send + Sync + 'static,
    {
        self.live.push(MountedLive {
            route,
            view: Some(Arc::new(render)),
        });
        self
    }

    /// Mounts a feature.
    #[must_use]
    pub fn feature<A: Aggregate>(mut self, feature: Feature<A, S>) -> Self {
        self.mounted
            .push((A::NAME.to_owned(), feature.base.clone()));
        let (router, check, ui) = feature.mount(Arc::clone(&self.hub), self.shutdown.clone());
        self.router = self.router.merge(router);
        self.checks.push(check);
        self.ui.push(ui);
        self
    }

    /// The forms, views and live routes of every feature, and the live queries, as data. A
    /// view's forms are the ones it renders in the feature's [`example`](Feature::example)
    /// states (or its initial state). Keep it in `triad.ui.json` with
    /// [`assert_ui_snapshot`](crate::assert_ui_snapshot); `cargo triad query ui_for` reads it.
    #[must_use]
    pub fn ui_manifest(&self) -> crate::ui::UiManifest {
        let catalog = self.runtime.catalog();
        crate::ui::UiManifest {
            app: catalog.app.clone(),
            features: self.ui.iter().map(|ui| ui()).collect(),
            live_queries: self
                .live
                .iter()
                .filter_map(|mounted| {
                    let name = mounted.route.name();
                    let query = catalog.queries.iter().find(|query| query.name == name)?;
                    Some(crate::ui::UiLiveQuery {
                        query: name.to_owned(),
                        live: format!("{}/live", query.route.trim_end_matches('/')),
                    })
                })
                .collect(),
        }
    }

    /// The app's stylesheet, served at a content-hashed URL that [`page`](crate::page) links.
    /// Usually `include_str!("../assets/app.css")`.
    #[must_use]
    pub fn stylesheet(self, css: &'static str) -> Self {
        crate::assets::set_stylesheet(css);
        self
    }

    /// The app's icon: an SVG that [`page`](crate::page) links at a content-hashed URL, and an
    /// `.ico` fallback served at `/favicon.ico` for browsers and tools that ask for it there.
    /// Usually `include_bytes!("../assets/favicon.svg")` and `include_bytes!("../assets/favicon.ico")`.
    /// Without it, pages declare an empty icon and `/favicon.ico` is not a route.
    #[must_use]
    pub fn favicon(self, svg: &'static [u8], ico: &'static [u8]) -> Self {
        crate::assets::set_favicon(svg, ico);
        self
    }

    /// Serves a file from inside the binary at `path`, cached for a year: put a version or hash
    /// in the path (`/assets/fonts/inter-4.1.woff2`). Use it for fonts, icons and images that
    /// the stylesheet or the markup points at. Text types are gzipped when the browser accepts
    /// it; already-compressed types (`font/woff2`, images) are sent as they are.
    #[must_use]
    pub fn asset(mut self, path: &str, bytes: &'static [u8], content_type: &'static str) -> Self {
        self.assets.push(crate::assets::Asset::new(
            path.to_owned(),
            bytes,
            content_type,
            true,
        ));
        self
    }

    /// The component gallery, at `/_triad/components` in debug builds. Release builds ignore
    /// it, so the example code is never reached and is left out of the binary. See
    /// [`gallery`](crate::gallery).
    #[must_use]
    #[cfg_attr(not(debug_assertions), allow(unused_mut, unused_variables))]
    pub fn gallery(mut self, gallery: crate::gallery::Gallery) -> Self {
        #[cfg(debug_assertions)]
        {
            self.gallery = Some(gallery);
        }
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
    ///
    /// Logs the store type and the mounted features. The binary logs the URL: this method does
    /// not bind a port.
    pub fn build(self) -> Router {
        let features: Vec<&str> = self
            .mounted
            .iter()
            .map(|(aggregate, _)| aggregate.as_str())
            .collect();
        tracing::info!(
            store = std::any::type_name::<S>(),
            ?features,
            "triad-web routes ready"
        );
        let mut assets = crate::assets::routes(self.shutdown.subscribe());
        for asset in self.assets {
            let asset = std::sync::Arc::new(asset);
            let path = asset.path.clone();
            assets = assets.route(
                &path,
                axum::routing::get(move |headers: HeaderMap| {
                    let asset = std::sync::Arc::clone(&asset);
                    async move { asset.respond(&headers) }
                }),
            );
        }
        #[cfg(debug_assertions)]
        if let Some(gallery) = self.gallery {
            assets = assets.merge(crate::gallery::routes(gallery));
        }
        // The dev dashboard reads this to say how commands reach each aggregate: through
        // these forms, a JSON route, or neither (processes and server code only).
        #[cfg(debug_assertions)]
        {
            let features = serde_json::Value::Array(
                self.mounted
                    .iter()
                    .map(|(aggregate, base)| {
                        serde_json::json!({
                            "aggregate": aggregate,
                            "base": base,
                            "commands": format!("{base}/{{id}}/commands/{{variant}}"),
                        })
                    })
                    .collect(),
            )
            .to_string();
            assets = assets.route(
                "/_triad/web/features",
                axum::routing::get(move || {
                    let features = features.clone();
                    async move {
                        (
                            [
                                (axum::http::header::CONTENT_TYPE, "application/json"),
                                (axum::http::header::CACHE_CONTROL, "no-store"),
                            ],
                            features,
                        )
                    }
                }),
            );
        }
        let queries = live_query_routes(&self.runtime, &self.query_hub, self.live);
        let app = self
            .router
            .merge(queries)
            .with_state(self.runtime)
            .merge(self.extra);
        let page_stream = crate::mux::routes(app.clone(), self.shutdown.clone());
        app.merge(page_stream)
            .merge(assets)
            .layer(axum::middleware::from_fn(crate::compress::layer))
            .layer(axum::middleware::from_fn(crate::security::layer))
    }
}

fn live_query_routes<S: Store + 'static>(
    runtime: &Shared<S>,
    hub: &Arc<QueryHub<S>>,
    mounted: Vec<MountedLive<S>>,
) -> Router<Shared<S>> {
    let mut router = Router::new();
    for mount in mounted {
        let name = mount.route.name().to_owned();
        let Some(model) = runtime
            .catalog()
            .queries
            .iter()
            .find(|query| query.name == name)
        else {
            tracing::warn!(query = %name, "live query is not in the catalog; it was not mounted");
            continue;
        };
        let projection = runtime
            .catalog()
            .projections
            .iter()
            .find(|projection| projection.name == model.projection);
        let on_request =
            projection.is_some_and(|projection| projection.lifecycle == Lifecycle::OnRequest);
        let reads = projection
            .map(|projection| aggregates_read(&projection.reads))
            .unwrap_or_default();
        let projection_name = model.projection.clone();
        let declared: Vec<String> = model
            .params
            .iter()
            .map(|param| param.name.clone())
            .collect();
        let template = format!("{}/live", model.route.trim_end_matches('/'));
        let hub = Arc::clone(hub);
        let path = template.clone();
        let call = LiveCall {
            name,
            template: path,
            declared,
            projection: projection_name,
            on_request,
            reads,
            view: mount.view,
            route: mount.route,
        };
        router = router.route(
            &template,
            get(move |state, request: Request| {
                serve_live_query(Arc::clone(&hub), call.clone(), state, request)
            }),
        );
    }
    router
}

fn aggregates_read(reads: &[String]) -> Vec<String> {
    let mut names = Vec::new();
    for read in reads {
        let name = read.split('.').next().unwrap_or(read);
        if !names.iter().any(|have: &String| have == name) {
            names.push(name.to_owned());
        }
    }
    names
}

struct LiveCall<S> {
    name: String,
    template: String,
    declared: Vec<String>,
    projection: String,
    on_request: bool,
    reads: Vec<String>,
    view: Option<QueryView>,
    route: QueryRoute<S>,
}

impl<S> Clone for LiveCall<S> {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            template: self.template.clone(),
            declared: self.declared.clone(),
            projection: self.projection.clone(),
            on_request: self.on_request,
            reads: self.reads.clone(),
            view: self.view.clone(),
            route: self.route.clone(),
        }
    }
}

async fn serve_live_query<S: Store + 'static>(
    hub: Arc<QueryHub<S>>,
    call: LiveCall<S>,
    State(runtime): State<Shared<S>>,
    request: Request,
) -> Response {
    let headers = request.headers().clone();
    if let Err(problem) = call.route.authorize_request(&headers) {
        return problem.into_response();
    }
    let path = request.uri().path().to_owned();
    let query = request.uri().query().map(str::to_owned);
    let mut params = query_params(&call.template, &path, query.as_deref());
    if let Some(unknown) = params
        .keys()
        .find(|key| !call.declared.iter().any(|name| name == *key))
    {
        return Problem::new(
            StatusCode::BAD_REQUEST,
            "triad.query",
            format!("unknown parameter `{unknown}`"),
        )
        .into_response();
    }
    if let Err(problem) = call.route.scope_params(&headers, &mut params) {
        return problem.into_response();
    }
    let element_id = crate::query_element_id_map(&call.name, &params);
    let render: Render = {
        let runtime = Arc::clone(&runtime);
        let name = call.name.clone();
        let params = params.clone();
        let element_id = element_id.clone();
        let view = call.view.clone();
        Arc::new(move || {
            let runtime = Arc::clone(&runtime);
            let name = name.clone();
            let params = params.clone();
            let element_id = element_id.clone();
            let view = view.clone();
            Box::pin(async move {
                let markup = match runtime.query(&name, &Value::Object(params.clone())).await {
                    Ok(value) => paint(&name, &element_id, &params, Some(value), &view),
                    Err(QueryExecError::NotFound) => {
                        paint(&name, &element_id, &params, None, &view)
                    }
                    Err(error) => html! {
                        div id=(element_id) class="triad-query" data-query=(name) {
                            p class="triad-error" { (live_query_error_text(&error)) }
                        }
                    },
                };
                Some(patch_elements(&markup.into_string()))
            })
        })
    };
    hub.start().await;
    let spec = WatchQuery {
        key: hub_key(&call.name, &params),
        projection: call.projection,
        on_request: call.on_request,
        reads: call.reads,
    };
    let (entry, is_new) = match hub.watch(spec, render) {
        Ok(found) => found,
        Err(()) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if is_new && !entry.refresh().await {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    crate::live::stream(entry, &headers, hub.subscribe())
}

/// Subscription key: the query name and the parameters after scope, as JSON with sorted keys.
/// A hyphen inside a value cannot collide with a second parameter.
fn hub_key(name: &str, params: &Map<String, Value>) -> String {
    let mut keys: Vec<&String> = params.keys().collect();
    keys.sort();
    let ordered: Map<String, Value> = keys
        .into_iter()
        .map(|key| (key.clone(), params[key].clone()))
        .collect();
    format!(
        "{name}\n{}",
        serde_json::to_string(&Value::Object(ordered)).unwrap_or_default()
    )
}

fn live_query_error_text(error: &QueryExecError) -> String {
    if matches!(error, QueryExecError::Rebuilding { .. }) {
        return "This answer is updating.".to_owned();
    }
    if cfg!(debug_assertions) {
        error.to_string()
    } else {
        "This answer could not be loaded. Try again shortly.".to_owned()
    }
}

fn paint(
    name: &str,
    element_id: &str,
    params: &Map<String, Value>,
    result: Option<Value>,
    view: &Option<QueryView>,
) -> Markup {
    if let Some(view) = view {
        return view(element_id.to_owned(), params.clone(), result);
    }
    html! {
        div id=(element_id) class="triad-query" data-query=(name) {
            @if let Some(value) = result {
                pre { (value) }
            } @else {
                p { "not found" }
            }
        }
    }
}

fn query_params(template: &str, path: &str, query: Option<&str>) -> Map<String, Value> {
    let mut params = Map::new();
    let template_parts: Vec<&str> = template.split('/').collect();
    let path_parts: Vec<&str> = path.split('/').collect();
    if template_parts.len() == path_parts.len() {
        for (pattern, value) in template_parts.iter().zip(path_parts.iter()) {
            if let Some(name) = pattern
                .strip_prefix('{')
                .and_then(|rest| rest.strip_suffix('}'))
            {
                params.insert(name.to_owned(), Value::String(percent_decode(value)));
            }
        }
    }
    if let Some(query) = query {
        if let Ok(pairs) = serde_urlencoded::from_str::<Vec<(String, String)>>(query) {
            for (key, value) in pairs {
                // Datastar appends `?datastar={}` to the GET that opens the stream.
                // It is not a query parameter.
                if key == "datastar" {
                    continue;
                }
                params.entry(key).or_insert(Value::String(value));
            }
        }
    }
    params
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("");
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                out.push(byte);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod live_query_tests {
    use super::*;
    use serde_json::{Map, json};

    #[test]
    fn hub_keys_do_not_confuse_a_hyphen_with_two_parameters() {
        let mut one = Map::new();
        one.insert("a".into(), json!("x-b-y"));
        let mut two = Map::new();
        two.insert("a".into(), json!("x"));
        two.insert("b".into(), json!("y"));
        assert_ne!(hub_key("Q", &one), hub_key("Q", &two));
    }

    #[test]
    fn a_rebuilding_query_says_it_is_updating() {
        let text = live_query_error_text(&QueryExecError::Rebuilding {
            projection: "Balance".into(),
            active_version: 1,
        });
        assert_eq!(text, "This answer is updating.");
    }
}
