//! The bank web app over an in-memory store.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt as _;
use tower::ServiceExt as _;
use triad_runtime::{MemoryStore, Runtime};

fn runtime() -> Arc<Runtime<MemoryStore>> {
    Arc::new(Runtime::new(&bank::app(), MemoryStore::new()))
}

async fn send(app: &axum::Router, request: Request<Body>) -> (StatusCode, String) {
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

fn form(uri: &str, body: &str) -> Request<Body> {
    Request::post(uri)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header("datastar-request", "true")
        .body(Body::from(body.to_owned()))
        .unwrap()
}

/// The form contract: every form in every example state matches the catalog. Rename a command
/// field in `bank` and this fails, naming the form and suggesting the new name.
#[test]
fn every_form_matches_the_catalog() {
    bank_web::web(runtime()).assert_forms();
}

#[tokio::test]
async fn open_deposit_and_withdraw_from_the_page() {
    let app = bank_web::router(runtime());
    let (status, html) = send(
        &app,
        Request::get("/accounts/a1").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Open account"), "{html}");

    let (_, sse) = send(
        &app,
        form(
            "/accounts/a1/commands/Open",
            "owner=ada&overdraft_limit_cents=500",
        ),
    )
    .await;
    assert!(sse.contains("$0.00"), "{sse}");
    let (_, sse) = send(
        &app,
        form("/accounts/a1/commands/Deposit", "amount_cents=1234"),
    )
    .await;
    assert!(sse.contains("$12.34"), "{sse}");
    let (_, sse) = send(
        &app,
        form("/accounts/a1/commands/Withdraw", "amount_cents=1500"),
    )
    .await;
    assert!(sse.contains("-$2.66"), "{sse}");
    assert!(sse.contains("amount negative"), "{sse}");

    let (_, sse) = send(
        &app,
        form("/accounts/a1/commands/Withdraw", "amount_cents=100000"),
    )
    .await;
    assert!(sse.contains("account-a1-withdraw-error"), "{sse}");
    assert!(sse.contains("account.insufficient_funds"), "{sse}");
}

#[tokio::test]
async fn home_new_account_api_and_dashboard_live_side_by_side() {
    let app = bank_web::router(runtime());
    let (status, html) = send(&app, Request::get("/").body(Body::empty()).unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("/accounts/new"));

    let response = app
        .clone()
        .oneshot(Request::get("/accounts/new").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let location = response.headers()[header::LOCATION].to_str().unwrap();
    assert!(location.starts_with("/accounts/0"), "{location}");

    // The JSON API answers under /api: an account nobody opened is a problem+json 404.
    let (status, body) = send(
        &app,
        Request::get("/api/accounts/a1")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("\"code\""), "{body}");
    let (status, _) = send(&app, Request::get("/_triad").body(Body::empty()).unwrap()).await;
    assert_eq!(status, StatusCode::OK);
}
