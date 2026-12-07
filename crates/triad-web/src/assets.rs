//! Static files served from inside the binary: the pinned Datastar bundle, the app's stylesheet
//! and (in debug builds) the auto-reload script.

use std::sync::OnceLock;

use axum::Router;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use tokio::sync::watch;

/// The Datastar release committed in `assets/` (MIT, see `assets/LICENSE-datastar.md`).
pub const DATASTAR_VERSION: &str = "1.0.4";

/// SHA-256 of `assets/datastar-1.0.4.js`, exactly as tagged upstream. A test checks it.
pub const DATASTAR_SHA256: &str =
    "727844adfc825ee651fb93c544a2a739986f9a21820a94524b35f0cac470cf91";

/// URL of the Datastar bundle. The version is in the name, so it is cached forever.
pub const DATASTAR_PATH: &str = "/_triad/web/datastar-1.0.4.js";

/// URL of the base styles for the markup triad-rs-web renders (error slots, dev notes).
pub const BASE_CSS_PATH: &str = "/_triad/web/triad.css";

/// Text formats gain from gzip; fonts and images are already compressed.
fn compressible(content_type: &str) -> bool {
    content_type.starts_with("text/")
        || content_type.contains("javascript")
        || content_type.contains("json")
        || content_type.contains("svg")
}

/// URL of the dev auto-reload script (served in debug builds only).
pub const RELOAD_SCRIPT_PATH: &str = "/_triad/web/reload.js";

/// URL of the page's one live stream: every live view and live query on a page, multiplexed.
/// [`page`](crate::page) opens it; see [`live_stream`](crate::live_stream).
pub const LIVE_STREAM_PATH: &str = "/_triad/web/live";

/// URL of the old dev auto-reload event stream (debug builds only). Pages no longer open it:
/// the page's live stream ([`LIVE_STREAM_PATH`]) carries the build id instead. Kept so a
/// script that still opens it keeps working.
pub const RELOAD_STREAM_PATH: &str = "/_triad/web/reload";

pub(crate) static DATASTAR_JS: &[u8] = include_bytes!("../assets/datastar-1.0.4.js");
pub(crate) static RELOAD_JS: &[u8] = include_bytes!("../assets/reload.js");
pub(crate) static BASE_CSS: &[u8] = include_bytes!("../assets/triad.css");

static STYLESHEET: OnceLock<Asset> = OnceLock::new();

/// One embedded file, with a gzip copy made on first request.
pub(crate) struct Asset {
    pub(crate) path: String,
    bytes: &'static [u8],
    content_type: &'static str,
    immutable: bool,
    gzipped: OnceLock<Vec<u8>>,
}

impl Asset {
    pub(crate) fn new(
        path: String,
        bytes: &'static [u8],
        content_type: &'static str,
        immutable: bool,
    ) -> Self {
        Self {
            path,
            bytes,
            content_type,
            immutable,
            gzipped: OnceLock::new(),
        }
    }

    pub(crate) fn respond(&self, headers: &HeaderMap) -> Response {
        let cache = if self.immutable {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        let mut response_headers = HeaderMap::new();
        response_headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static(self.content_type),
        );
        response_headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
        response_headers.insert(header::VARY, HeaderValue::from_static("accept-encoding"));
        if accepts_gzip(headers) && compressible(self.content_type) {
            let body = self.gzipped.get_or_init(|| gzip(self.bytes)).clone();
            response_headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
            (StatusCode::OK, response_headers, body).into_response()
        } else {
            (StatusCode::OK, response_headers, self.bytes).into_response()
        }
    }
}

/// Registers the app's stylesheet (one per process) and returns its URL, which includes a hash
/// of the content so browsers can cache it forever.
pub(crate) fn set_stylesheet(css: &'static str) -> String {
    let asset = STYLESHEET.get_or_init(|| {
        let path = format!("/_triad/web/app-{:016x}.css", fnv1a(css.as_bytes()));
        Asset::new(path, css.as_bytes(), "text/css; charset=utf-8", true)
    });
    asset.path.clone()
}

/// The stylesheet registered with [`WebApp::stylesheet`](crate::WebApp::stylesheet), if any.
pub(crate) fn stylesheet() -> Option<&'static Asset> {
    STYLESHEET.get()
}

/// The URL [`page`](crate::page) links to for the app's stylesheet, if one is registered.
#[must_use]
pub fn stylesheet_path() -> Option<&'static str> {
    STYLESHEET.get().map(|asset| asset.path.as_str())
}

/// Where browsers look for an icon when a page names none. [`WebApp::favicon`] serves it.
///
/// [`WebApp::favicon`]: crate::WebApp::favicon
pub const FAVICON_ICO_PATH: &str = "/favicon.ico";

/// The app's icon: the SVG [`page`](crate::page) links, and the `.ico` fallback.
pub(crate) struct Favicon {
    pub(crate) svg: Asset,
    pub(crate) ico: Asset,
}

static FAVICON: OnceLock<Favicon> = OnceLock::new();

/// Registers the app's icon (one per process) and returns the SVG's URL, which includes a hash
/// of the content so browsers can cache it forever. The `.ico` is at [`FAVICON_ICO_PATH`].
pub(crate) fn set_favicon(svg: &'static [u8], ico: &'static [u8]) -> String {
    let favicon = FAVICON.get_or_init(|| Favicon {
        svg: Asset::new(
            format!("/_triad/web/icon-{:016x}.svg", fnv1a(svg)),
            svg,
            "image/svg+xml",
            true,
        ),
        ico: Asset::new(FAVICON_ICO_PATH.into(), ico, "image/x-icon", false),
    });
    favicon.svg.path.clone()
}

/// The URL [`page`](crate::page) links to for the app's SVG icon, if one is registered with
/// [`WebApp::favicon`](crate::WebApp::favicon).
#[must_use]
pub fn favicon_path() -> Option<&'static str> {
    FAVICON.get().map(|favicon| favicon.svg.path.as_str())
}

static DATASTAR: OnceLock<Asset> = OnceLock::new();
static BASE: OnceLock<Asset> = OnceLock::new();
static RELOAD: OnceLock<Asset> = OnceLock::new();

/// The `/_triad/web/*` routes. `shutdown` ends the dev reload stream.
pub(crate) fn routes(shutdown: watch::Receiver<bool>) -> Router {
    let mut router = Router::new()
        .route(
            DATASTAR_PATH,
            get(|headers: HeaderMap| async move {
                DATASTAR
                    .get_or_init(|| {
                        Asset::new(
                            DATASTAR_PATH.into(),
                            DATASTAR_JS,
                            "text/javascript; charset=utf-8",
                            true,
                        )
                    })
                    .respond(&headers)
            }),
        )
        .route(
            BASE_CSS_PATH,
            get(|headers: HeaderMap| async move {
                BASE.get_or_init(|| {
                    Asset::new(
                        BASE_CSS_PATH.into(),
                        BASE_CSS,
                        "text/css; charset=utf-8",
                        false,
                    )
                })
                .respond(&headers)
            }),
        );
    if let Some(sheet) = stylesheet() {
        router = router.route(
            &sheet.path,
            get(move |headers: HeaderMap| async move { sheet.respond(&headers) }),
        );
    }
    if let Some(favicon) = FAVICON.get() {
        router = router
            .route(
                &favicon.svg.path,
                get(move |headers: HeaderMap| async move { favicon.svg.respond(&headers) }),
            )
            .route(
                &favicon.ico.path,
                get(move |headers: HeaderMap| async move { favicon.ico.respond(&headers) }),
            );
    }
    if cfg!(debug_assertions) {
        router = router
            .route(
                RELOAD_SCRIPT_PATH,
                get(|headers: HeaderMap| async move {
                    RELOAD
                        .get_or_init(|| {
                            Asset::new(
                                RELOAD_SCRIPT_PATH.into(),
                                RELOAD_JS,
                                "text/javascript; charset=utf-8",
                                false,
                            )
                        })
                        .respond(&headers)
                }),
            )
            .route(
                RELOAD_STREAM_PATH,
                get(move || {
                    let shutdown = shutdown.clone();
                    async move { reload_stream(shutdown).await }
                }),
            );
    } else {
        // Release builds do not serve the reload stream; keep the signal so the signature
        // matches debug builds.
        drop(shutdown);
    }
    router
}

/// Sends this process's build id, then keeps the connection open until `shutdown`. After a
/// restart the browser reconnects, sees a new id and reloads (see `assets/reload.js`).
async fn reload_stream(shutdown: watch::Receiver<bool>) -> Response {
    let build = build_id();
    let first = format!("retry: 500\ndata: {build}\n\n");
    let body =
        futures_util::stream::unfold((Some(first), shutdown), |(next, mut shutdown)| async move {
            if *shutdown.borrow() {
                return None;
            }
            let text = match next {
                Some(text) => text,
                None => {
                    tokio::select! {
                        biased;
                        changed = shutdown.changed() => {
                            if changed.is_err() || *shutdown.borrow_and_update() {
                                return None;
                            }
                            crate::sse::KEEP_ALIVE.to_owned()
                        }
                        () = tokio::time::sleep(crate::live::KEEP_ALIVE_EVERY) => {
                            crate::sse::KEEP_ALIVE.to_owned()
                        }
                    }
                }
            };
            Some((
                Ok::<_, std::convert::Infallible>(axum::body::Bytes::from(text)),
                (None, shutdown),
            ))
        });
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/event-stream"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        axum::body::Body::from_stream(body),
    )
        .into_response()
}

/// This process's id, new on every start. Debug pages reload when it changes.
pub(crate) fn build_id() -> &'static str {
    static BUILD: OnceLock<String> = OnceLock::new();
    BUILD.get_or_init(|| uuid::Uuid::now_v7().to_string())
}

pub(crate) fn accepts_gzip(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::ACCEPT_ENCODING)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|coding| {
            let mut parts = coding.trim().split(';');
            let name = parts.next().unwrap_or_default().trim();
            let refused = parts.any(|p| p.trim().replace(' ', "") == "q=0");
            name.eq_ignore_ascii_case("gzip") && !refused
        })
}

pub(crate) fn gzip(bytes: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    // Writing to a Vec cannot fail.
    let _ = encoder.write_all(bytes);
    encoder.finish().unwrap_or_default()
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gzip_is_negotiated_and_refusable() {
        let mut headers = HeaderMap::new();
        assert!(!accepts_gzip(&headers));
        headers.insert(
            header::ACCEPT_ENCODING,
            HeaderValue::from_static("br, gzip"),
        );
        assert!(accepts_gzip(&headers));
        headers.insert(
            header::ACCEPT_ENCODING,
            HeaderValue::from_static("gzip;q=0"),
        );
        assert!(!accepts_gzip(&headers));
    }
}
