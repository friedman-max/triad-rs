//! Pawtrace's web front end: the shop and the back office, server-rendered with triad-rs-web.
//!
//! ```text
//! src/
//!   main.rs          starts the server
//!   lib.rs           this file: the stylesheet, fonts, gallery, features and pages
//!   components/      every component, with its gallery examples
//!   shop/            the storefront: pages and the cart feature
//!   admin/           the back office: pages and one feature per aggregate
//!   tour.rs          the guided tour (debug builds), quoting the code it explains
//! ```

pub mod accounts;
pub mod admin;
pub mod components;
pub mod driver;
pub mod format;
pub mod identity;
pub mod read;
pub mod seed;
pub mod session;
pub mod shell;
pub mod shop;
pub mod tour;

use axum::Router;
use axum::middleware;
use triad_http::{Api, Shared};
use triad_runtime::Store;
use triad_web::WebApp;

/// Tokens first, then components: one stylesheet, served at a content-hashed URL.
pub const STYLESHEET: &str = concat!(
    include_str!("../assets/tokens.css"),
    include_str!("../assets/app.css")
);

/// Self-hosted fonts: path, bytes. The version is in the name, so they are cached for a year.
pub const FONTS: [(&str, &[u8]); 6] = [
    (
        "/assets/fonts/inter-var-5.3.woff2",
        include_bytes!("../assets/fonts/inter-var-5.3.woff2"),
    ),
    (
        "/assets/fonts/space-grotesk-var-5.3.woff2",
        include_bytes!("../assets/fonts/space-grotesk-var-5.3.woff2"),
    ),
    (
        "/assets/fonts/jetbrains-mono-var-5.3.woff2",
        include_bytes!("../assets/fonts/jetbrains-mono-var-5.3.woff2"),
    ),
    (
        "/assets/fonts/ibm-plex-sans-var-5.3.woff2",
        include_bytes!("../assets/fonts/ibm-plex-sans-var-5.3.woff2"),
    ),
    (
        "/assets/fonts/ibm-plex-mono-400-5.3.woff2",
        include_bytes!("../assets/fonts/ibm-plex-mono-400-5.3.woff2"),
    ),
    (
        "/assets/fonts/ibm-plex-mono-500-5.3.woff2",
        include_bytes!("../assets/fonts/ibm-plex-mono-500-5.3.woff2"),
    ),
];

/// The paw in the browser tab: an SVG for current browsers, an `.ico` at `/favicon.ico` for the rest.
pub const FAVICON_SVG: &[u8] = include_bytes!("../assets/favicon.svg");

/// The `.ico` fallback (16, 32 and 48 px), drawn from the same shapes as [`FAVICON_SVG`].
pub const FAVICON_ICO: &[u8] = include_bytes!("../assets/favicon.ico");

/// The UI: stylesheet, favicon, fonts, the component gallery (debug builds) and every feature and page.
pub fn web<S: Store + 'static>(runtime: Shared<S>) -> WebApp<S> {
    let mut web = WebApp::new(runtime.clone())
        .stylesheet(STYLESHEET)
        .asset(
            "/assets/products/paw-v1.svg",
            include_bytes!("../assets/products/paw-v1.svg"),
            "image/svg+xml",
        )
        .favicon(FAVICON_SVG, FAVICON_ICO)
        .gallery(components::gallery())
        .feature(shop::cart::feature());
    for (path, bytes) in FONTS {
        web = web.asset(path, bytes, "font/woff2");
    }
    let web = web.merge(Router::new().route(
        "/assets/products/{*path}",
        axum::routing::get(|| async {
            (
                [(axum::http::header::CONTENT_TYPE, "image/svg+xml")],
                include_bytes!("../assets/products/paw-v1.svg").as_slice(),
            )
        }),
    ));
    let web = shop::account::mount(web);
    let web = shop::pages::live(web, &runtime);
    let web = web.merge(shop::pages::routes(runtime.clone()));
    let web = web.merge(shop::account::routes(runtime.clone()));
    admin::mount(web, runtime)
}

/// The UI plus the JSON API under `/api`, a liveness check at `/healthz` and, in debug builds,
/// the dev dashboard at `/_triad` and the guided tour at `/_triad/tour`.
pub fn app<S: Store + 'static>(runtime: Shared<S>) -> WebApp<S> {
    let mut api = Api::new(runtime.clone());
    let mut web = web(runtime.clone());
    if cfg!(debug_assertions) {
        api = api.dev_dashboard().walkthrough(tour::TOUR);
        for link in tour::surfaces() {
            api = api.dashboard_link(link.href, link.label);
        }
        web = web.merge(tour::routes(runtime));
    }
    let api = [
        "OrderDetail",
        "OrderHistory",
        "CustomerDetail",
        "PendingPayments",
        "PurchaseOrders",
        "PurchaseOrderDetail",
    ]
    .into_iter()
    .fold(api, Api::query);
    web.merge(api.build())
        .merge(Router::new().route("/healthz", axum::routing::get(|| async { "ok" })))
}

/// Builds the app and installs the session middleware.
pub fn finish<S: Store + 'static>(web: WebApp<S>, runtime: Shared<S>) -> Router {
    web.build()
        .layer(middleware::from_fn_with_state(
            runtime,
            admin::catalog_validation::validate::<S>,
        ))
        .layer(middleware::from_fn(identity::identify))
}

/// Everything the server serves, for tests. Identity headers come only from the session cookie.
pub fn router<S: Store + 'static>(runtime: Shared<S>) -> Router {
    finish(app(runtime.clone()), runtime)
}
