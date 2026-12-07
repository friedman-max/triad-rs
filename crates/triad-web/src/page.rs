//! The HTML document around your views.

use maud::{DOCTYPE, Markup, html};

use crate::assets::{
    BASE_CSS_PATH, DATASTAR_PATH, FAVICON_ICO_PATH, RELOAD_SCRIPT_PATH, favicon_path,
    stylesheet_path,
};

/// A full HTML page: the pinned Datastar bundle, the base styles, your stylesheet (see
/// [`WebApp::stylesheet`](crate::WebApp::stylesheet)), your icon (see
/// [`WebApp::favicon`](crate::WebApp::favicon)) and, in debug builds, auto-reload.
///
/// Every live region in `body` shares one SSE connection ([`live_stream`](crate::live_stream)).
///
/// ```
/// use triad_web::maud::html;
///
/// let html = triad_web::page("Accounts", html! { h1 { "Accounts" } }).into_string();
/// assert!(html.starts_with("<!DOCTYPE html>"));
/// assert!(html.contains("datastar-1.0.4.js"));
/// ```
#[must_use]
pub fn page(title: &str, body: Markup) -> Markup {
    html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                @if let Some(icon) = favicon_path() {
                    link rel="icon" href=(FAVICON_ICO_PATH) sizes="32x32";
                    link rel="icon" href=(icon) type="image/svg+xml";
                } @else {
                    // An empty icon, so the browser does not request /favicon.ico.
                    link rel="icon" href="data:,";
                }
                title { (title) }
                link rel="stylesheet" href=(BASE_CSS_PATH);
                @if let Some(path) = stylesheet_path() {
                    link rel="stylesheet" href=(path);
                }
                script type="module" src=(DATASTAR_PATH) {}
                @if cfg!(debug_assertions) {
                    script type="module" src=(RELOAD_SCRIPT_PATH) {}
                }
            }
            body {
                (body)
                (crate::live_stream(&body))
            }
        }
    }
}
