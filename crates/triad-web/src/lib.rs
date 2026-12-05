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

pub use feature::{Denied, Feature, View, WebApp};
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
