//! The dev dashboard explorer: pick an aggregate, open a stream, run a query, read the log.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use bank::Account;
use http_body_util::BodyExt;
use serde_json::json;
use tower::ServiceExt;
use triad_http::{Api, Problem, QueryRoute};
use triad_runtime::{MemoryStore, ProjectionRunner, Runtime};

fn router(dashboard: bool) -> (Router, Arc<MemoryStore>) {
    let store = Arc::new(MemoryStore::new());
    let runtime = Arc::new(Runtime::new(&bank::app(), Arc::clone(&store)));
    let mut api = Api::new(Arc::clone(&runtime))
        .aggregate::<Account>()
        .query_route(QueryRoute::new("Balance").authorize(|headers| {
            if headers.get("x-actor").is_none() {
                Err(Problem::new(
                    StatusCode::UNAUTHORIZED,
                    "triad.unauthorized",
                    "sign in",
                ))
            } else {
                Ok(())
            }
        }));
    if dashboard {
        api = api.dev_dashboard();
    }
    (api.build(), store)
}

async fn text(app: &Router, method: &str, uri: &str, actor: Option<&str>) -> (StatusCode, String) {
    let mut request = Request::builder().method(method).uri(uri);
    if let Some(actor) = actor {
        request = request.header("x-actor", actor);
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

async fn command(app: &Router, id: &str, body: serde_json::Value) {
    let request = Request::builder()
        .method("POST")
        .uri(format!("/accounts/{id}/commands"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn the_explorer_is_not_mounted_unless_asked() {
    let (app, _) = router(false);
    let (status, _) = text(&app, "GET", "/_triad/x/streams", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_visitor_reaches_a_stream_and_a_query_without_typing_an_id() {
    let (app, store) = router(true);
    command(
        &app,
        "a1",
        json!({"Open": {"owner": "ada", "overdraft_limit_cents": 0}}),
    )
    .await;
    command(&app, "a1", json!({"Deposit": {"amount_cents": 500}})).await;
    ProjectionRunner::new(&bank::app(), Arc::clone(&store))
        .catch_up()
        .await
        .unwrap();

    let (status, home) = text(&app, "GET", "/_triad/x/streams", None).await;
    assert_eq!(status, StatusCode::OK, "{home}");
    assert!(home.contains("href=\"/_triad/x/streams/Account\""));
    assert!(home.len() < 50_000, "page is {} bytes", home.len());
    assert!(
        !home.contains("<script>"),
        "scripts are external files, not inline"
    );
    assert!(home.contains("/_triad/datastar-1.0.4.js"));

    let (status, list) = text(&app, "GET", "/_triad/x/streams/Account", None).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert!(
        list.contains("href=\"/_triad/x/streams/Account/a1\""),
        "the stream id is a link, not a blank box: {list}"
    );
    assert!(!list.contains("placeholder=\"id\""));

    let (status, detail) = text(&app, "GET", "/_triad/x/streams/Account/a1", None).await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert!(detail.contains("Opened"));
    assert!(detail.contains("Deposited"));
    assert!(detail.contains("payload"));
    assert!(detail.contains("/_triad/x/trace/"));

    let (status, form) = text(&app, "GET", "/_triad/x/queries/Balance", None).await;
    assert_eq!(status, StatusCode::OK, "{form}");
    assert!(form.contains("<select"), "the id is a picker: {form}");
    assert!(form.contains(">a1</option>"), "{form}");

    let (status, denied) = text(&app, "GET", "/_triad/x/queries/Balance?id=a1", None).await;
    assert_eq!(status, StatusCode::OK, "{denied}");
    assert!(denied.contains("sign in"), "{denied}");

    let (status, ran) = text(&app, "GET", "/_triad/x/queries/Balance?id=a1", Some("ada")).await;
    assert_eq!(status, StatusCode::OK, "{ran}");
    assert!(ran.contains("500"), "{ran}");
    assert!(ran.contains("GET /accounts/a1/balance"));

    let (status, log) = text(&app, "GET", "/_triad/x/log", None).await;
    assert_eq!(status, StatusCode::OK, "{log}");
    assert!(log.contains("payload"));
    assert!(log.contains("metadata"));
    assert!(log.contains("trace"));
    assert!(log.contains("projection lag"));
    assert!(log.contains("Deposited"));

    let (status, trace) = text(&app, "GET", "/_triad/x/trace/1", None).await;
    assert_eq!(status, StatusCode::OK, "{trace}");
    assert!(trace.contains("/_triad/x/streams/Account/a1"));
    assert!(trace.contains("Opened"));

    let (status, script) = text(&app, "GET", "/_triad/dashboard.js", None).await;
    assert_eq!(status, StatusCode::OK, "{script}");
    assert!(
        script.contains("\"Datastar-Request\": \"true\""),
        "Try's Send must pass the header WebApp requires"
    );
}

#[tokio::test]
async fn a_long_stream_pages_and_keeps_its_real_version() {
    let (app, _) = router(true);
    command(
        &app,
        "long",
        json!({"Open": {"owner": "ada", "overdraft_limit_cents": 0}}),
    )
    .await;
    for _ in 0..51 {
        command(&app, "long", json!({"Deposit": {"amount_cents": 1}})).await;
    }
    let (status, first) = text(&app, "GET", "/_triad/x/streams/Account/long", None).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert!(
        first.contains("version 52"),
        "the version is the stream's, not the last row on this page: {first}"
    );
    assert!(first.contains("Next page"), "{first}");
    assert!(
        !first.contains("<td>52</td>"),
        "the newest event stays on the next page: {first}"
    );
    let next_href = href_of(&first, "Next page");
    let (status, next) = text(&app, "GET", &next_href, None).await;
    assert_eq!(status, StatusCode::OK, "{next}");
    assert!(next.contains("version 52"), "{next}");
    assert!(next.contains("<td>52</td>"), "{next}");
}

/// Loads `dashboard.js` and opens `#event/N`. The old page crashed because `findIndex` was
/// named `at`, which shadowed the time helper, and the effects list called `at` as a function.
#[test]
fn the_event_page_renders_and_a_stream_names_an_open_hole() {
    let output = std::process::Command::new("node")
        .arg("e2e/event-view.mjs")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("node is installed");
    assert!(
        output.status.success(),
        "event page\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn href_of(html: &str, label: &str) -> String {
    let at = html.find(label).expect("link label");
    let start = html[..at].rfind("href=\"").expect("href") + 6;
    let end = start + html[start..].find('"').expect("end of href");
    html[start..end].replace("&amp;", "&")
}

#[tokio::test]
async fn a_process_filter_wins_over_an_actor_filter() {
    let (app, _) = router(true);
    command_as(
        &app,
        "p1",
        "ada",
        json!({"Open": {"owner": "ada", "overdraft_limit_cents": 0}}),
    )
    .await;
    command_as(
        &app,
        "p1",
        "process:billing",
        json!({"Deposit": {"amount_cents": 1}}),
    )
    .await;
    let (status, page) = text(&app, "GET", "/_triad/x/log?actor=ada&process=billing", None).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert!(page.contains("value=\"billing\" selected"), "{page}");
    assert!(
        !page.contains("value=\"ada\" selected"),
        "the ignored actor filter still looked selected: {page}"
    );
    let rows = page.split("id=\"log-rows\"").nth(1).unwrap_or("");
    assert!(rows.contains("Deposited"), "{rows}");
    assert!(
        !rows.contains("Opened"),
        "ada's event was still listed: {rows}"
    );
}

async fn command_as(app: &Router, id: &str, actor: &str, body: serde_json::Value) {
    let request = Request::builder()
        .method("POST")
        .uri(format!("/accounts/{id}/commands"))
        .header("content-type", "application/json")
        .header("x-actor", actor)
        .body(Body::from(body.to_string()))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn a_live_tail_past_the_cap_asks_the_client_to_wait() {
    let (app, _) = router(true);
    let open_tail = || {
        app.clone().oneshot(
            Request::builder()
                .uri("/_triad/x/log/tail")
                .body(Body::empty())
                .unwrap(),
        )
    };
    let mut open = Vec::new();
    for _ in 0..8 {
        let response = open_tail().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        open.push(response);
    }
    let capped = open_tail().await.unwrap();
    assert_eq!(capped.status(), StatusCode::OK);
    let bytes = capped.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("tail cap reached"), "{text}");
    assert!(text.contains("retry: 120000"), "{text}");
    drop(open);

    let again = open_tail().await.unwrap();
    assert_eq!(again.status(), StatusCode::OK);
    let mut body = again.into_body();
    let frame = tokio::time::timeout(std::time::Duration::from_secs(2), body.frame())
        .await
        .expect("a freed slot streams a frame")
        .expect("body frame")
        .expect("frame data");
    let data = frame
        .into_data()
        .unwrap_or_else(|frame| panic!("expected data, got {frame:?}"));
    let text = String::from_utf8_lossy(&data);
    assert!(
        text.contains("keep-alive") || text.contains("data:"),
        "{text}"
    );
}
