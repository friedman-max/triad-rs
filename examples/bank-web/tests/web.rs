//! The bank web app over an in-memory store.

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt as _;
use tower::ServiceExt as _;
use triad_runtime::{MemoryStore, ProjectionRunner, Runtime};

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
/// `triad.ui.json`: which views render which command's form, and the live routes.
/// `cargo triad -p bank-triad query ui_for Account.Deposit` reads it. Regenerate with
/// `TRIAD_UPDATE=1 cargo test -p bank-web --test web`.
#[test]
fn the_ui_manifest_is_current() {
    let manifest = bank_web::web(runtime()).ui_manifest();
    let deposit = manifest.features[0]
        .views
        .iter()
        .any(|view| view.forms.iter().any(|form| form == "Account.Deposit"));
    assert!(
        deposit,
        "the account page renders the Deposit form: {manifest:?}"
    );
    triad_web::assert_ui_snapshot(
        &manifest,
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("triad.ui.json"),
    );
}

#[test]
fn every_form_matches_the_catalog() {
    bank_web::web(runtime()).assert_forms();
}

#[tokio::test]
async fn open_deposit_and_withdraw_from_the_page() {
    let store = Arc::new(MemoryStore::new());
    let app = bank_web::router(Arc::new(Runtime::new(&bank::app(), Arc::clone(&store))));
    let runner = ProjectionRunner::new(&bank::app(), store);
    let (status, html) = send(
        &app,
        Request::get("/accounts/a1").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Open account"), "{html}");
    assert!(
        html.contains(r#"data-triad-live="/accounts/a1/balance/live""#),
        "the page subscribes to the live balance query: {html}"
    );
    assert!(
        html.contains(r#"data-triad-live="/accounts/a1/live""#),
        "and to the account view: {html}"
    );
    assert_eq!(
        html.matches("@get(").count(),
        1,
        "both regions share one stream: {html}"
    );
    assert!(
        html.contains("@get('/_triad/web/live?s=%2Faccounts%2Fa1%2Fbalance%2Flive&amp;s=%2Faccounts%2Fa1%2Flive'"),
        "{html}"
    );

    let (_, sse) = send(
        &app,
        form(
            "/accounts/a1/commands/Open",
            "owner=ada&overdraft_limit_cents=500",
        ),
    )
    .await;
    assert!(sse.contains("Account.Deposit"), "{sse}");
    runner.catch_up().await.unwrap();
    let balance = live_balance(&app).await;
    assert!(balance.contains("$0.00"), "{balance}");
    let (_, sse) = send(
        &app,
        form("/accounts/a1/commands/Deposit", "amount_cents=1234"),
    )
    .await;
    assert!(sse.contains("data-version=\"2\""), "{sse}");
    runner.catch_up().await.unwrap();
    let balance = live_balance(&app).await;
    assert!(balance.contains("$12.34"), "{balance}");
    let _ = send(
        &app,
        form("/accounts/a1/commands/Withdraw", "amount_cents=1500"),
    )
    .await;
    runner.catch_up().await.unwrap();
    let balance = live_balance(&app).await;
    assert!(balance.contains("-$2.66"), "{balance}");
    assert!(balance.contains("amount negative"), "{balance}");

    let (_, sse) = send(
        &app,
        form("/accounts/a1/commands/Withdraw", "amount_cents=100000"),
    )
    .await;
    assert!(sse.contains("account-a1-withdraw-error"), "{sse}");
    assert!(sse.contains("account.insufficient_funds"), "{sse}");
}

async fn live_balance(app: &axum::Router) -> String {
    let response = app
        .clone()
        .oneshot(
            Request::get("/accounts/a1/balance/live")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let mut body = response.into_body();
    let frame = tokio::time::timeout(Duration::from_secs(2), body.frame())
        .await
        .expect("a live-query frame")
        .expect("the stream is open")
        .expect("no body error");
    String::from_utf8_lossy(frame.data_ref().expect("a data frame")).into_owned()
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

/// Try's Send posts JSON at the app's own command route. WebApp rejects that POST unless it
/// carries `Datastar-Request: true`, the same check the app's forms pass.
#[tokio::test]
async fn try_send_reaches_a_webapp_route_only_with_the_datastar_header() {
    let app = bank_web::router(runtime());
    let body = r#"{"Open":{"owner":"ada","overdraft_limit_cents":0}}"#;
    let denied = Request::post("/api/accounts/try-1/commands")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap();
    let (status, text) = send(&app, denied).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{text}");
    assert!(text.contains("Datastar-Request"), "{text}");

    let allowed = Request::post("/api/accounts/try-1/commands")
        .header(header::CONTENT_TYPE, "application/json")
        .header("datastar-request", "true")
        .body(Body::from(body.to_owned()))
        .unwrap();
    let (status, text) = send(&app, allowed).await;
    assert_eq!(status, StatusCode::OK, "{text}");

    let (status, script) = send(
        &app,
        Request::get("/_triad/dashboard.js")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        script.contains("\"Datastar-Request\": \"true\""),
        "the explorer script served by WebApp sets the header"
    );
}
