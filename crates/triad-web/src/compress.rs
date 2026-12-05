//! Gzip for HTML pages and other small text responses.
//!
//! Assets and SSE streams compress themselves; this layer covers the rest: pages, fragments and
//! JSON. It skips anything already encoded, streams (`text/event-stream`), and bodies too small
//! to gain from it.

use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderValue, header};
use axum::middleware::Next;
use axum::response::Response;

use crate::assets::{accepts_gzip, gzip};

/// Bodies under this size are sent as they are: the gzip header costs more than it saves.
const MIN_BYTES: usize = 1024;
/// Larger bodies are left alone rather than buffered whole.
const MAX_BYTES: usize = 8 * 1024 * 1024;

pub(crate) async fn layer(request: Request, next: Next) -> Response {
    let wants_gzip = accepts_gzip(request.headers());
    let response = next.run(request).await;
    if !wants_gzip || !compressible(&response) {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, MAX_BYTES).await else {
        // The body was too large or failed while reading; a 500 is all that is left to send.
        return Response::builder()
            .status(axum::http::StatusCode::INTERNAL_SERVER_ERROR)
            .body(Body::empty())
            .unwrap_or_default();
    };
    parts
        .headers
        .append(header::VARY, HeaderValue::from_static("accept-encoding"));
    if bytes.len() < MIN_BYTES {
        return Response::from_parts(parts, Body::from(bytes));
    }
    let packed = gzip(&bytes);
    parts.headers.remove(header::CONTENT_LENGTH);
    parts
        .headers
        .insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
    Response::from_parts(parts, Body::from(packed))
}

fn compressible(response: &Response) -> bool {
    let headers = response.headers();
    if headers.contains_key(header::CONTENT_ENCODING) {
        return false;
    }
    let Some(kind) = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    let small_enough = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok())
        .is_none_or(|len| len <= MAX_BYTES);
    small_enough
        && (kind.starts_with("text/html")
            || kind.starts_with("application/json")
            || kind.starts_with("application/problem+json"))
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::routing::get;
    use tower::ServiceExt as _;

    use super::*;

    fn app() -> Router {
        Router::new()
            .route(
                "/big",
                get(|| async { maud::PreEscaped("<p>paw</p>".repeat(400)) }),
            )
            .route(
                "/small",
                get(|| async { maud::PreEscaped("<p>paw</p>".to_owned()) }),
            )
            .layer(axum::middleware::from_fn(layer))
    }

    async fn get_with(path: &str, gzip: bool) -> Response {
        let mut request = Request::builder().uri(path);
        if gzip {
            request = request.header(header::ACCEPT_ENCODING, "gzip, br");
        }
        app()
            .oneshot(request.body(Body::empty()).expect("request"))
            .await
            .expect("response")
    }

    #[tokio::test]
    async fn pages_are_gzipped_when_the_browser_asks() {
        let response = get_with("/big", true).await;
        assert_eq!(response.headers()[header::CONTENT_ENCODING], "gzip");
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        assert!(
            body.len() < 200,
            "4 KB of repeated HTML packs small, got {}",
            body.len()
        );
    }

    #[tokio::test]
    async fn small_pages_and_plain_clients_are_left_alone() {
        assert!(
            !get_with("/small", true)
                .await
                .headers()
                .contains_key(header::CONTENT_ENCODING)
        );
        assert!(
            !get_with("/big", false)
                .await
                .headers()
                .contains_key(header::CONTENT_ENCODING)
        );
    }
}
