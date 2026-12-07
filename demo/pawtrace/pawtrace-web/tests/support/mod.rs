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
    pawtrace_web::accounts::Accounts::shared().seed_demo_credentials();
    pawtrace_web::accounts::ensure_staff(&runtime)
        .await
        .unwrap();
    runtime
}

/// Runs the processes until the log is quiet, then catches the projections up: what the
/// background tasks do in the server.
pub async fn settle(runtime: &Shared) {
    // The first pass stamps Payment.Requested at `now`. The second pass is after the
    // configured delay, still inside the timeout, so the provider answers without sleeping.
    let now = driver::now_ms();
    driver::settle(runtime, &|| now).await.unwrap();
    let due = now + i64::try_from(driver::payment_config().delay_ms).unwrap_or(1_500) + 1;
    driver::settle(runtime, &move || due).await.unwrap();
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

/// A page, as the test visitor. Back-office URLs also send the seeded admin's cookie.
pub async fn get(app: &Router, uri: &str) -> (StatusCode, String) {
    let request = Request::get(uri)
        .header(header::COOKIE, cookies(app, uri).await)
        .body(Body::empty())
        .unwrap();
    send(app, request).await
}

/// A page, as the test visitor with the theme cookie set to `theme` (`light`, `dark`, `system`).
pub async fn get_themed(app: &Router, uri: &str, theme: &str) -> (StatusCode, String) {
    let request = Request::get(uri)
        .header(
            header::COOKIE,
            format!("{}; pt_theme={theme}", cookies(app, uri).await),
        )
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
        .header(header::COOKIE, cookies(app, uri).await)
        .header("datastar-request", "true")
        .body(Body::empty())
        .unwrap();
    send(app, request).await
}

/// A form post from Datastar, as the test visitor.
pub async fn post(app: &Router, uri: &str, body: &str) -> (StatusCode, String) {
    let request = Request::post(uri)
        .header(header::COOKIE, cookies(app, uri).await)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header("datastar-request", "true")
        .body(Body::from(body.to_owned()))
        .unwrap();
    send(app, request).await
}

/// Every `@get` URL in a page that opens a live stream (one whose path ends in `/live`).
pub fn live_streams(html: &str) -> Vec<String> {
    html.split("@get('")
        .skip(1)
        .filter_map(|rest| rest.split('\'').next())
        .filter(|url| {
            url.split('?')
                .next()
                .is_some_and(|path| path.ends_with("/live"))
        })
        .map(|url| url.replace("&amp;", "&"))
        .collect()
}

/// Opens the live stream `url` as the browser that loaded `page` would (the same cookies).
pub async fn open_live(app: &Router, page: &str, url: &str) -> Body {
    use tower::ServiceExt as _;
    let request = Request::get(url)
        .header(header::COOKIE, cookies(app, page).await)
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK, "{url}");
    response.into_body()
}

/// Reads a live stream until every needle has arrived since the call.
pub async fn read_until(body: &mut Body, needles: &[&str]) -> String {
    let mut seen = String::new();
    while !needles.iter().all(|needle| seen.contains(needle)) {
        let frame = tokio::time::timeout(std::time::Duration::from_secs(5), body.frame())
            .await
            .unwrap_or_else(|_| panic!("{needles:?} within 5s; got {seen}"))
            .expect("the stream is open")
            .expect("no body error");
        if let Some(data) = frame.data_ref() {
            seen.push_str(&String::from_utf8_lossy(data));
        }
    }
    seen
}

async fn cookies(app: &Router, uri: &str) -> String {
    let mut cookie = format!("pt_session={VISITOR}");
    if uri.starts_with("/admin") && !uri.starts_with("/admin/login") {
        cookie.push_str("; pt_admin=");
        cookie.push_str(&admin_token(app).await);
    }
    cookie
}

async fn admin_token(app: &Router) -> String {
    static TOKEN: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
    if let Some(token) = TOKEN.lock().expect("admin token").clone() {
        return token;
    }
    let request = Request::post("/admin/login")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(header::HOST, "127.0.0.1")
        .header(header::ORIGIN, "http://127.0.0.1")
        .header("sec-fetch-site", "same-origin")
        .body(Body::from("email=sam%40pawtrace.demo&password=demo-admin"))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let raw = response
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    let token = raw
        .split(';')
        .next()
        .and_then(|pair| pair.split_once('='))
        .map(|(_, value)| value.to_owned())
        .unwrap_or_default();
    *TOKEN.lock().expect("admin token") = Some(token.clone());
    token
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
