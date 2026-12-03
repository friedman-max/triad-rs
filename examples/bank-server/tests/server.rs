//! The service surface with the in-memory store (no Docker, no AWS).

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use bank_server::{AnyStore, AppState, router};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;
use triad_runtime::{MemoryStore, Runtime};

fn app() -> axum::Router {
    let store = AnyStore::Memory(Arc::new(MemoryStore::new()));
    router(AppState {
        runtime: Arc::new(Runtime::new(&bank::app(), store)),
        exports: None,
    })
}

async fn call(method: &str, uri: &str, body: &str) -> (StatusCode, Value) {
    let response = app()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header("content-type", "application/json")
                .body(Body::from(body.to_owned()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn health_and_readiness_answer_without_dependencies() {
    assert_eq!(call("GET", "/healthz", "").await.0, StatusCode::OK);
    assert_eq!(call("GET", "/readyz", "").await.0, StatusCode::OK);
}

#[tokio::test]
async fn exports_are_501_until_a_bucket_is_configured() {
    let (status, body) = call("POST", "/accounts/a/export", "").await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
    assert_eq!(body["code"], "triad.not_configured");
}

#[tokio::test]
async fn commands_are_routed_through_the_registry() {
    let (status, body) = call(
        "POST",
        "/accounts/acc-9/commands",
        r#"{"Open":{"owner":"bob","overdraft_limit_cents":100}}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["events"][0]["Opened"]["owner"], "bob");
}
