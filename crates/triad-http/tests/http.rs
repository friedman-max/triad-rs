//! The HTTP routes against the in-memory store, mounted for the bank example.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use bank::Account;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use triad_http::{aggregate_routes, model_routes};
use triad_runtime::{MemoryStore, Runtime};

fn app() -> Router {
    let rt = Arc::new(Runtime::new(&bank::app(), MemoryStore::new()));
    aggregate_routes::<Account, MemoryStore>("/accounts")
        .merge(model_routes())
        .with_state(rt)
}

async fn send(
    app: &Router,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, String, Value) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let content_type = response
        .headers()
        .get("content-type")
        .map(|v| v.to_str().unwrap().to_owned())
        .unwrap_or_default();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, content_type, json)
}

#[tokio::test]
async fn open_deposit_and_read_back() {
    let app = app();
    let open = json!({"Open": {"owner": "alice", "overdraft_limit_cents": 0}});
    let (status, _, body) = send(&app, "POST", "/accounts/acc-1/commands", Some(open)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["version"], 1);
    let deposit = json!({"Deposit": {"amount_cents": 500}});
    let (status, _, body) = send(&app, "POST", "/accounts/acc-1/commands", Some(deposit)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["events"],
        json!([{"Deposited": {"amount_cents": 500}}])
    );
    let (status, _, body) = send(&app, "GET", "/accounts/acc-1", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["state"]["balance_cents"], 500);
}

#[tokio::test]
async fn domain_errors_use_the_declared_status_and_code() {
    let app = app();
    let withdraw = json!({"Withdraw": {"amount_cents": 1}});
    let (status, content_type, body) =
        send(&app, "POST", "/accounts/nope/commands", Some(withdraw)).await;
    assert_eq!(status, StatusCode::CONFLICT); // account.not_open is declared with http 409
    assert_eq!(content_type, "application/problem+json");
    assert_eq!(body["code"], "account.not_open");
    assert_eq!(body["hint"], "Send Open first.");
    assert_eq!(body["error"], json!("NotOpen"));
}

#[tokio::test]
async fn domain_error_fields_are_in_the_error_member() {
    let app = app();
    let open = json!({"Open": {"owner": "ada", "overdraft_limit_cents": 0}});
    send(&app, "POST", "/accounts/e1/commands", Some(open)).await;
    let withdraw = json!({"Withdraw": {"amount_cents": 700}});
    let (status, _, body) = send(&app, "POST", "/accounts/e1/commands", Some(withdraw)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["error"],
        json!({"InsufficientFunds": {"requested_cents": 700, "available_cents": 0}})
    );
}

#[tokio::test]
async fn malformed_commands_are_400_with_the_command_list() {
    let app = app();
    let (status, _, body) = send(
        &app,
        "POST",
        "/accounts/a/commands",
        Some(json!({"Close": {}})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "triad.invalid_command");
    assert!(
        body["hint"]
            .as_str()
            .unwrap()
            .contains("Open, Deposit, Withdraw")
    );
}

#[tokio::test]
async fn unknown_aggregates_are_404_and_model_is_served() {
    let app = app();
    let (status, _, body) = send(&app, "GET", "/accounts/never", None).await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::NOT_FOUND, Some("triad.not_found"))
    );
    let (status, _, model) = send(&app, "GET", "/model", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(model["app"], "bank");
    assert_eq!(model["aggregates"][0]["name"], "Account");
}
