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
//!
//! The Datastar bundle is vendored (version [`assets::DATASTAR_VERSION`], MIT) and served from
//! the binary; nothing loads from a CDN. Maud is re-exported as [`maud`]; because `html!` expands
//! to `extern crate maud`, add `maud = "0.27"` to the crate that writes templates (Cargo resolves
//! it to the same version).

mod feature;
mod forms;
mod live;
mod page;
mod security;
mod shutdown;

pub mod assets;
pub mod sse;

pub use maud;

pub use feature::{Denied, Feature, QueryView, View, WebApp};
pub use forms::{
    CommandForm, FormError, FormProblem, IDEMPOTENCY_FIELD, UI_FIELD_PREFIX, busy, check_forms,
    decode_command,
};
pub use page::page;
pub use security::CONTENT_SECURITY_POLICY;
pub use shutdown::{SHUTDOWN_GRACE, Shutdown, shutdown_signal, shutdown_signal_for};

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

/// The element a page renders for a live query. Datastar GETs `url`; the first SSE event
/// replaces the inner div, whose id is [`query_element_id`].
#[must_use]
pub fn query_host(url: &str, element_id: &str) -> maud::Markup {
    let open = url.replace('\\', "\\\\").replace('\'', "\\'");
    maud::html! {
        div class="triad-live" data-init=(format!("@get('{open}')")) {
            div id=(element_id) class="triad-query" {
                p class="amount muted" { "…" }
            }
        }
    }
}
