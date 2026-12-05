//! Shared by the web tests: a seeded store, requests, and the page-weight budget.
#![allow(dead_code)] // each test file uses part of this

use std::io::Write as _;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use flate2::Compression;
use flate2::write::GzEncoder;
use http_body_util::BodyExt as _;
use pawtrace_web::{driver, seed};
use tower::ServiceExt as _;
use triad_runtime::{MemoryStore, ProjectionRunner, Runtime};

/// 2026-12-05 12:00 UTC.
pub const NOW: i64 = 1_796_472_000_000;

/// A test visitor's session token (the cookie holds 12 lowercase hex digits).
pub const VISITOR: &str = "0123456789ab";

/// HTML plus CSS, gzipped, per page.
pub const PAGE_BUDGET: usize = 50 * 1024;

pub type Shared = Arc<Runtime<Arc<MemoryStore>>>;

/// A month of seeded history, with every projection caught up.
pub async fn seeded() -> Shared {
    let store = Arc::new(MemoryStore::new());
    let runtime = Arc::new(Runtime::new(&pawtrace::app(), Arc::clone(&store)));
    seed::seed(&runtime, NOW).await.unwrap();
    catch_up(&runtime).await;
    runtime
}

/// Runs the processes until the log is quiet, then catches the projections up: what the
/// background tasks do in the server.
pub async fn settle(runtime: &Shared) {
    driver::settle(runtime, &|| NOW).await.unwrap();
    catch_up(runtime).await;
}

async fn catch_up(runtime: &Shared) {
    ProjectionRunner::new(&pawtrace::app(), Arc::clone(runtime.store()))
        .catch_up()
        .await
        .unwrap();
}

pub fn router(runtime: &Shared) -> Router {
    pawtrace_web::router(Arc::clone(runtime))
}

/// A page, as the test visitor.
pub async fn get(app: &Router, uri: &str) -> (StatusCode, String) {
    let request = Request::get(uri)
        .header(header::COOKIE, format!("pt_session={VISITOR}"))
        .body(Body::empty())
        .unwrap();
    send(app, request).await
}

/// A response header, as the test visitor sees it.
pub async fn header_of(app: &Router, uri: &str, name: header::HeaderName) -> Option<String> {
    use tower::ServiceExt as _;
    let request = Request::get(uri).body(Body::empty()).unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    response
        .headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
}

/// A Datastar `@get` (a table's sort, a lazy panel): answered with a patch.
pub async fn datastar_get(app: &Router, uri: &str) -> (StatusCode, String) {
    let request = Request::get(uri)
        .header(header::COOKIE, format!("pt_session={VISITOR}"))
        .header("datastar-request", "true")
        .body(Body::empty())
        .unwrap();
    send(app, request).await
}

/// A form post from Datastar, as the test visitor.
pub async fn post(app: &Router, uri: &str, body: &str) -> (StatusCode, String) {
    let request = Request::post(uri)
        .header(header::COOKIE, format!("pt_session={VISITOR}"))
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header("datastar-request", "true")
        .body(Body::from(body.to_owned()))
        .unwrap();
    send(app, request).await
}

async fn send(app: &Router, request: Request<Body>) -> (StatusCode, String) {
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

fn gzipped(bytes: &[u8]) -> usize {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap().len()
}

/// The page's HTML and the stylesheet, each gzipped as the server would send them.
pub fn weight(html: &str) -> usize {
    gzipped(html.as_bytes()) + gzipped(pawtrace_web::STYLESHEET.as_bytes())
}

/// Fails when a page goes over [`PAGE_BUDGET`]; returns its weight.
#[track_caller]
pub fn assert_light(uri: &str, html: &str) -> usize {
    let bytes = weight(html);
    assert!(
        bytes < PAGE_BUDGET,
        "{uri} weighs {bytes} bytes gzipped (HTML + CSS); the budget is {PAGE_BUDGET}"
    );
    eprintln!("page weight {uri}: {bytes} bytes");
    bytes
}
