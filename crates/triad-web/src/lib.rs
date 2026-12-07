#![doc = include_str!("../README.md")]
//!
//! `triad-rs-web`: server-rendered UI for triad apps.
//!
//! Views are [Maud](https://maud.lambda.xyz) templates over your aggregate's state. Forms are
//! commands: a [`CommandForm`] posts with [Datastar](https://data-star.dev)'s form mode, the
//! server decodes the fields with the command's JSON Schema from the catalog, runs the command,
//! and patches the page. Every open page stays live over server-sent events. There is no JSON
//! API and no client state to keep in sync: the browser shows what the server renders.
//!
//! ```no_run
//! use std::sync::Arc;
//!
//! use bank::{Account, AccountCommand};
//! use triad_runtime::{MemoryStore, Runtime};
//! use triad_web::prelude::*;
//!
//! fn account(view: View<'_, Account>) -> Markup {
//!     let deposit = CommandForm::new::<Account>(view.id, "Deposit");
//!     html! {
//!         p { "Balance: " (view.state.balance_cents) " cents" }
//!         (deposit.render(html! {
//!             input name="amount_cents" type="number" min="1" required;
//!             button { "Deposit" }
//!         }))
//!     }
//! }
//!
//! # async fn run() -> std::io::Result<()> {
//! let runtime = Arc::new(Runtime::new(&bank::app(), MemoryStore::new()));
//! let web = WebApp::new(runtime).feature(Feature::new(account));
//! let shutdown = web.shutdown_handle();
//! let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
//! axum::serve(listener, web.build())
//!     .with_graceful_shutdown(triad_web::shutdown_signal(shutdown))
//!     .await
//! # }
//! ```
//!
//! Open `http://127.0.0.1:3000/accounts/acc-1` in two windows: a deposit in one shows in both.
//!
//! * [`Feature`] — one aggregate's view, page and routes.
//! * [`WebApp`] — mounts features, assets, security headers and live updates; checks forms.
//! * [`CommandForm`] — a form that sends one command; [`check_forms`] tests it against the catalog.
//! * [`page`] — the HTML document (Datastar, styles, dev auto-reload).
//! * [`sse`] — the Datastar event format, for your own streams.
//! * [`gallery`] — a component gallery at `/_triad/components` (debug builds).
//!
//! The Datastar bundle is vendored (version [`assets::DATASTAR_VERSION`], MIT) and served from
//! the binary; nothing loads from a CDN. Maud is re-exported as [`maud`]; because `html!` expands
//! to `extern crate maud`, add `maud = "0.27"` to the crate that writes templates (Cargo resolves
//! it to the same version).

mod compress;
mod feature;
mod forms;
mod live;
mod mux;
mod page;
mod security;
mod shutdown;
mod ui;

pub mod assets;
pub mod gallery;
pub mod sse;
pub mod teach;

pub use maud;

pub use feature::{Denied, Feature, QueryView, View, WebApp};
pub use forms::{
    CommandForm, FormError, FormProblem, IDEMPOTENCY_FIELD, INSTANCE_FIELD, UI_FIELD_PREFIX,
    VERSION_FIELD, VIEW_FIELD, busy, check_forms, decode_command,
};
pub use page::page;
pub use security::{CONTENT_SECURITY_POLICY, FRAMEABLE_CONTENT_SECURITY_POLICY};
pub use shutdown::{SHUTDOWN_GRACE, Shutdown, shutdown_signal, shutdown_signal_for};
pub use ui::{UiFeature, UiLiveQuery, UiManifest, UiView, assert_ui_snapshot};

/// Everything a feature module usually needs: `use triad_web::prelude::*;`.
///
/// `html!` expands to `extern crate maud`, so a crate that writes templates also lists
/// `maud = "0.27"` in its `Cargo.toml`; Cargo then uses the same Maud as `triad-rs-web`.
pub mod prelude {
    pub use crate::maud::{Markup, PreEscaped, html};
    pub use crate::{CommandForm, Denied, Feature, View, WebApp, busy, page, view_id};
}

/// The DOM `id` of an aggregate's live view (`Account` `acc-1` → `account-acc-1`). Live updates
/// and form results replace the element with this id.
#[must_use]
pub fn view_id<A: triad_core::Aggregate>(id: &A::Id) -> String {
    view_dom_id(A::NAME, &id.to_string())
}

/// The DOM `id` of a named view ([`Feature::view`]): `cart-c1--badge` for the `badge` view of
/// `Cart` `c1`. An empty name is the main view, [`view_id`].
#[must_use]
pub fn named_view_id<A: triad_core::Aggregate>(id: &A::Id, name: &str) -> String {
    let main = view_id::<A>(id);
    if name.is_empty() {
        main
    } else {
        format!("{main}--{}", forms::dom_safe(name))
    }
}

/// Puts an aggregate's view on a page you render yourself, kept live like a feature's page:
/// `base` is the feature's base path, `view` a [`Feature::view`] name (`""` for the main view),
/// and `markup` what that view renders for the current state at `version`.
///
/// The region names its route (`GET {base}/{id}/live?view={name}`) and opens nothing itself:
/// [`page`] opens one stream for every live region on the page ([`live_stream`]).
///
/// ```
/// use triad_web::live_view;
/// use triad_web::maud::html;
///
/// let id = "acc-1".to_owned();
/// let html = live_view::<bank::Account>("/accounts", &id, "summary", 3, html! { p { "$5.00" } })
///     .into_string();
/// assert!(html.contains(r#"data-triad-live="/accounts/acc-1/live?view=summary""#));
/// assert!(html.contains("id=\"account-acc-1--summary\""));
/// ```
#[must_use]
pub fn live_view<A: triad_core::Aggregate>(
    base: &str,
    id: &A::Id,
    view: &str,
    version: u64,
    markup: maud::Markup,
) -> maud::Markup {
    let mut url = format!(
        "{}/{}/live",
        base.trim_end_matches('/'),
        forms::path_segment(&id.to_string())
    );
    if !view.is_empty() {
        url.push_str("?view=");
        url.push_str(&forms::path_segment(view));
    }
    mux::region(&url, view_frame::<A>(id, view, version, markup))
}

/// The element that opens a page's one live stream: `GET /_triad/web/live` with every live
/// region in `body` ([`live_view`], [`live_query_view`], a feature's page). [`page`] adds it;
/// call it yourself only for a document you build without [`page`], and put it inside
/// `<body>`, after `body`.
///
/// A browser allows six HTTP/1.1 connections per site, so a page holds one stream, however
/// many live regions it shows. A Datastar patch that adds live regions to a page can also
/// patch this element (its id is `triad-live`): the browser then reopens the stream with the
/// new set. Empty when `body` has no live region, except in debug builds, where the same
/// stream reloads the page after the server restarts.
///
/// ```
/// use triad_web::maud::html;
/// use triad_web::{live_query_view, live_stream};
///
/// let body = html! {
///     (live_query_view("/q/dashboard/live", "query-dashboard-all", html! { "…" }))
///     (live_query_view("/q/funnel/live", "query-funnel-all", html! { "…" }))
/// };
/// let html = live_stream(&body).into_string();
/// assert_eq!(html.matches("@get(").count(), 1);
/// assert!(html.contains("/_triad/web/live?s=%2Fq%2Fdashboard%2Flive&amp;s=%2Fq%2Ffunnel%2Flive"));
/// ```
#[must_use]
pub fn live_stream(body: &maud::Markup) -> maud::Markup {
    mux::live_stream(body)
}

/// Puts an aggregate's view on a page without a live stream: the view changes only when a form
/// on the page asks for it back ([`CommandForm::view`]). Use it where nothing else changes the
/// aggregate while the page is open. Live regions share one connection per page, so this is a
/// choice about what should change on its own, not about connections.
///
/// ```
/// use triad_web::view_frame;
/// use triad_web::maud::html;
///
/// let id = "acc-1".to_owned();
/// let html = view_frame::<bank::Account>(&id, "summary", 3, html! { p { "$5.00" } }).into_string();
/// assert_eq!(html, r#"<div id="account-acc-1--summary" class="triad-view" data-version="3"><p>$5.00</p></div>"#);
/// ```
#[must_use]
pub fn view_frame<A: triad_core::Aggregate>(
    id: &A::Id,
    view: &str,
    version: u64,
    markup: maud::Markup,
) -> maud::Markup {
    maud::html! {
        div id=(named_view_id::<A>(id, view)) class="triad-view" data-version=(version) { (markup) }
    }
}

pub(crate) fn view_dom_id(aggregate: &str, id: &str) -> String {
    format!("{}-{}", forms::kebab(aggregate), forms::dom_safe(id))
}

/// DOM id of a live query answer (`Balance` with `id=acc-1` → `query-balance-id-acc-1`).
///
/// The page and the SSE patch must use the same id. Parameter order does not matter.
#[must_use]
pub fn query_element_id(name: &str, params: &[(&str, &str)]) -> String {
    let pairs: Vec<(String, String)> = params
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect();
    element_id_from(name, &pairs)
}

pub(crate) fn query_element_id_map(
    name: &str,
    params: &serde_json::Map<String, serde_json::Value>,
) -> String {
    let pairs: Vec<(String, String)> = params
        .iter()
        .filter_map(|(key, value)| value.as_str().map(|text| (key.clone(), text.to_owned())))
        .collect();
    element_id_from(name, &pairs)
}

fn element_id_from(name: &str, pairs: &[(String, String)]) -> String {
    let mut parts: Vec<String> = pairs
        .iter()
        .map(|(key, value)| format!("{key}-{value}"))
        .collect();
    parts.sort();
    let key = if parts.is_empty() {
        "all".to_owned()
    } else {
        parts.join("-")
    };
    format!("query-{}-{}", forms::kebab(name), forms::dom_safe(&key))
}

/// The SSE path for a live query: the declared route, with `{name}` filled in, plus `/live`.
/// Parameters that are not path placeholders are a query string.
#[must_use]
pub fn live_query_path(route: &str, params: &[(&str, &str)]) -> String {
    let mut path = route.to_owned();
    let mut extra = Vec::new();
    for (name, value) in params {
        let token = format!("{{{name}}}");
        let encoded = forms::path_segment(value);
        if let Some(found) = path.find(&token) {
            path.replace_range(found..found + token.len(), &encoded);
        } else {
            extra.push(format!("{}={}", forms::path_segment(name), encoded));
        }
    }
    let mut url = format!("{}/live", path.trim_end_matches('/'));
    if !extra.is_empty() {
        url.push('?');
        url.push_str(&extra.join("&"));
    }
    url
}

/// The element a page renders for a live query, with a placeholder until the first event:
/// [`live_query_view`] with `…` inside.
#[must_use]
pub fn query_host(url: &str, element_id: &str) -> maud::Markup {
    live_query_view(
        url,
        element_id,
        maud::html! { p class="amount muted" { "…" } },
    )
}

/// A live query on a page, rendered now and kept current: `url` is the query's `/live` route
/// ([`live_query_path`]), `element_id` its [`query_element_id`], and `markup` the answer as
/// rendered for this request. Each event from the route replaces the inner element. Like
/// [`live_view`], it opens nothing itself: the page's one stream carries it.
///
/// ```
/// use triad_web::live_query_view;
/// use triad_web::maud::html;
///
/// let html = live_query_view("/q/dashboard/live", "query-dashboard-all", html! { "3 orders" })
///     .into_string();
/// assert_eq!(
///     html,
///     r#"<div class="triad-live" data-triad-live="/q/dashboard/live"><div id="query-dashboard-all" class="triad-query">3 orders</div></div>"#
/// );
/// ```
#[must_use]
pub fn live_query_view(url: &str, element_id: &str, markup: maud::Markup) -> maud::Markup {
    mux::region(
        url,
        maud::html! {
            div id=(element_id) class="triad-query" { (markup) }
        },
    )
}
