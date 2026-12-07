//! One SSE connection per page.
//!
//! A browser allows six HTTP/1.1 connections per site. A page with one stream per live view
//! (and a second tab of it) used them up, and form posts then waited in the browser's queue.
//! [`page`](crate::page) now opens one stream, `GET /_triad/web/live?s=...&s=...`, that carries
//! every live view and live query on the page. Each `s` is the path of a view's own `/live`
//! route. This module opens each of those routes inside the process, with the browser's
//! headers (so `authorize` and `scope` run as before), and merges their events into one
//! response. Each event already targets its element by id, so nothing else changes.

use axum::Router;
use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, Request, StatusCode, Uri, header};
use axum::response::Response;
use axum::routing::get;
use futures_util::StreamExt as _;
use maud::{Markup, html};
use tower_service::Service as _;

use crate::Shutdown;
use crate::assets::LIVE_STREAM_PATH;
use crate::live::Events;
use crate::sse::KEEP_ALIVE;

/// Live regions one page stream subscribes to. Further `s` values are ignored.
pub(crate) const MAX_SUBSCRIPTIONS: usize = 32;

/// The longest `s` value accepted.
const MAX_TARGET_LEN: usize = 2048;

/// The attribute that marks a live region and names its `/live` route.
pub(crate) const LIVE_ATTR: &str = "data-triad-live";

/// The id of the debug build marker the page stream patches (see `assets/reload.js`).
pub(crate) const BUILD_ID: &str = "triad-build";

/// `GET /_triad/web/live`. `app` is the router the subscriptions are opened on: every
/// feature, live query and merged route, without this one.
pub(crate) fn routes(app: Router, shutdown: Shutdown) -> Router {
    Router::new().route(
        LIVE_STREAM_PATH,
        get(move |headers: HeaderMap, uri: Uri| {
            let app = app.clone();
            let shutdown = shutdown.subscribe();
            async move { serve(app, headers, uri, shutdown).await }
        }),
    )
}

async fn serve(
    app: Router,
    headers: HeaderMap,
    uri: Uri,
    shutdown: tokio::sync::watch::Receiver<bool>,
) -> Response {
    let targets = subscriptions(uri.query());
    let opened =
        futures_util::future::join_all(targets.iter().map(|target| open(&app, target, &headers)))
            .await;
    let mut streams: Vec<Events> = Vec::with_capacity(opened.len() + 1);
    if cfg!(debug_assertions) {
        let marker = crate::sse::patch_elements(&build_marker().into_string());
        streams.push(Box::pin(futures_util::stream::once(async move {
            Bytes::from(marker)
        })));
    }
    streams.extend(opened.into_iter().flatten());
    // With no subscription left the response still stays open: it carries keep-alives and,
    // in debug builds, tells the page about a restart when it reconnects.
    let merged = futures_util::stream::select_all(streams).chain(futures_util::stream::pending());
    crate::live::respond(Box::pin(merged), &headers, shutdown)
}

/// The `s` values of the query string that name a live route, without repeats.
pub(crate) fn subscriptions(query: Option<&str>) -> Vec<String> {
    let pairs: Vec<(String, String)> = query
        .and_then(|query| serde_urlencoded::from_str(query).ok())
        .unwrap_or_default();
    let mut targets: Vec<String> = Vec::new();
    for (key, target) in pairs {
        if key != "s" || !allowed(&target) || targets.contains(&target) {
            continue;
        }
        if targets.len() == MAX_SUBSCRIPTIONS {
            tracing::warn!(
                max = MAX_SUBSCRIPTIONS,
                "a page asked for more live regions than one stream carries; the rest are not live"
            );
            break;
        }
        targets.push(target);
    }
    targets
}

/// A same-origin path whose route ends in `/live`. Anything else is not a live region.
fn allowed(target: &str) -> bool {
    let path = target.split('?').next().unwrap_or_default();
    target.len() <= MAX_TARGET_LEN
        && path.starts_with('/')
        && !path.starts_with("//")
        && !target.contains(['\\', '#'])
        && path.ends_with("/live")
        && path != LIVE_STREAM_PATH
}

/// Opens one subscription. `None` (logged) when the route refuses it or is not a stream.
async fn open(app: &Router, target: &str, headers: &HeaderMap) -> Option<Events> {
    let mut request = Request::get(target).body(Body::empty()).ok()?;
    *request.headers_mut() = headers.clone();
    // The merged stream compresses once; each part must arrive as plain text.
    request.headers_mut().remove(header::ACCEPT_ENCODING);
    let mut app = app.clone();
    let response: Response = match app.call(request).await {
        Ok(response) => response,
        Err(never) => match never {},
    };
    let is_stream = response.status() == StatusCode::OK
        && response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|kind| kind.starts_with("text/event-stream"));
    if !is_stream {
        tracing::debug!(
            target,
            status = response.status().as_u16(),
            "a live region was refused; it stays as rendered"
        );
        return None;
    }
    let events = response
        .into_body()
        .into_data_stream()
        .take_while(|frame| std::future::ready(frame.is_ok()))
        .filter_map(|frame| std::future::ready(frame.ok()))
        // The merged stream sends its own keep-alive; one per part would be noise.
        .filter(|text| std::future::ready(text.as_ref() != KEEP_ALIVE.as_bytes()));
    Some(Box::pin(events))
}

/// The element that opens the page's one live stream for every live region in `body`.
///
/// Empty when `body` has no live region, except in debug builds, where the stream also
/// reloads the page after a restart.
pub(crate) fn live_stream(body: &Markup) -> Markup {
    let targets = regions(&body.0);
    if targets.is_empty() && !cfg!(debug_assertions) {
        return html! {};
    }
    let mut url = LIVE_STREAM_PATH.to_owned();
    let pairs: Vec<(&str, &str)> = targets.iter().map(|t| ("s", t.as_str())).collect();
    if let Ok(query) = serde_urlencoded::to_string(&pairs) {
        if !query.is_empty() {
            url.push('?');
            url.push_str(&query);
        }
    }
    let open = url.replace('\\', "\\\\").replace('\'', "\\'");
    // A clean close (shutdown, a deploy) reconnects too, and the first events after a
    // reconnect are the current views. Debug builds keep trying through a rebuild.
    let options = if cfg!(debug_assertions) {
        "{retry: 'always', retryMaxWait: 2000, retryMaxCount: 1000}"
    } else {
        "{retry: 'always'}"
    };
    html! {
        div id="triad-live" hidden data-init=(format!("@get('{open}', {options})")) {
            @if cfg!(debug_assertions) { (build_marker()) }
        }
    }
}

fn build_marker() -> Markup {
    html! { i id=(BUILD_ID) translate="no" { (crate::assets::build_id()) } }
}

/// Every `data-triad-live` value in rendered HTML, in order, without repeats.
fn regions(html: &str) -> Vec<String> {
    let needle = format!("{LIVE_ATTR}=\"");
    let mut found: Vec<String> = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find(&needle) {
        rest = &rest[start + needle.len()..];
        let Some(end) = rest.find('"') else { break };
        let target = unescape(&rest[..end]);
        rest = &rest[end..];
        if allowed(&target) && !found.contains(&target) {
            found.push(target);
        }
    }
    found
}

/// Undoes Maud's attribute escaping (`&`, `<`, `>`, `"`).
fn unescape(value: &str) -> String {
    value
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// A live region: `inner` is replaced by the events of `url`, a `/live` route.
pub(crate) fn region(url: &str, inner: Markup) -> Markup {
    html! {
        div class="triad-live" data-triad-live=(url) { (inner) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_same_origin_live_routes_are_subscriptions() {
        assert!(allowed("/accounts/a1/live"));
        assert!(allowed("/accounts/a1/live?view=badge"));
        assert!(!allowed("//evil.example/live"));
        assert!(!allowed("https://evil.example/live"));
        assert!(!allowed("/accounts/a1"));
        assert!(!allowed("/accounts/a1/commands/Open"));
        assert!(!allowed(LIVE_STREAM_PATH));
        assert!(!allowed("/a\\b/live"));
    }

    #[test]
    fn subscriptions_drop_repeats_and_unrelated_parameters() {
        let found = subscriptions(Some(
            "s=%2Fa%2F1%2Flive&datastar=%7B%7D&s=%2Fa%2F1%2Flive&s=%2Fb&s=%2Fq%2Flive%3Fx%3D1",
        ));
        assert_eq!(found, ["/a/1/live", "/q/live?x=1"]);
    }

    #[test]
    fn subscriptions_stop_at_the_cap() {
        let query: Vec<String> = (0..MAX_SUBSCRIPTIONS + 5)
            .map(|n| format!("s=%2Fa%2F{n}%2Flive"))
            .collect();
        assert_eq!(
            subscriptions(Some(&query.join("&"))).len(),
            MAX_SUBSCRIPTIONS
        );
    }

    #[test]
    fn regions_read_back_what_maud_escaped() {
        let html = html! {
            (region("/q/live?a=1&b=2", html! {}))
            (region("/accounts/a1/live", html! {}))
            (region("/accounts/a1/live", html! {}))
        };
        assert_eq!(
            regions(&html.into_string()),
            ["/q/live?a=1&b=2", "/accounts/a1/live"]
        );
    }
}
