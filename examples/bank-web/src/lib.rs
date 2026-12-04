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
use triad_http::{Api, Shared};
use triad_runtime::Store;
use triad_web::WebApp;

/// The UI. Tests call [`WebApp::check_forms`] on this.
pub fn web<S: Store + 'static>(runtime: Shared<S>) -> WebApp<S> {
    WebApp::new(runtime)
        .stylesheet(include_str!("../assets/app.css"))
        .feature(features::accounts::feature())
        .merge(layout::routes())
}

/// Everything the server serves: the UI, plus the JSON API under `/api` and, in debug builds,
/// the triad dev dashboard at `/_triad`.
pub fn router<S: Store + 'static>(runtime: Shared<S>) -> Router {
    let mut api = Api::new(runtime.clone()).aggregate_at::<bank::Account>("/api/accounts");
    if cfg!(debug_assertions) {
        api = api.dev_dashboard();
    }
    web(runtime).merge(api.build()).build()
}
