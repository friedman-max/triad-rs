//! The bank as a web app. Each folder under `features/` is one aggregate's UI.
//!
//! ```text
//! src/
//!   main.rs              starts the server
//!   lib.rs               this file: mounts the features
//!   layout.rs            the page shell and the home page
//!   features/accounts/
//!     mod.rs             the feature: routes, who may use it, example states for the form check
//!     views.rs           Maud templates over `bank::Account`
//! ```

pub mod features;
pub mod layout;

use axum::Router;
use triad_http::{Api, QueryRoute, Shared};
use triad_runtime::Store;
use triad_web::WebApp;

/// The UI. Tests call [`WebApp::check_forms`] on this.
pub fn web<S: Store + 'static>(runtime: Shared<S>) -> WebApp<S> {
    WebApp::new(runtime)
        .stylesheet(include_str!("../assets/app.css"))
        .live_query_rendered(QueryRoute::new("Balance"), features::accounts::balance)
        .feature(features::accounts::feature())
        .merge(layout::routes())
}

/// The UI plus the JSON API under `/api` and, in debug builds, the dev dashboard at `/_triad`.
///
/// [`WebApp::shutdown_handle`](triad_web::WebApp::shutdown_handle) is the signal `main` passes
/// to `with_graceful_shutdown`, so an open live view or live balance query does not keep the
/// process running.
pub fn app<S: Store + 'static>(runtime: Shared<S>) -> WebApp<S> {
    let mut api = Api::new(runtime.clone()).aggregate_at::<bank::Account>("/api/accounts");
    if cfg!(debug_assertions) {
        api = api.dev_dashboard();
    }
    web(runtime).merge(api.build())
}

/// Everything the server serves. Tests use this; `main` uses [`app`] so it can shut the live
/// streams down.
pub fn router<S: Store + 'static>(runtime: Shared<S>) -> Router {
    app(runtime).build()
}
