//! The HTTP routes against the in-memory store, mounted for the bank example.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use bank::{Account, AccountCommand};
use http_body_util::BodyExt;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tower::ServiceExt;
use triad_core::{
    Aggregate, App, CommandDecl, Ctx, Declaration, DomainError, ErrorDecl, EventDecl, Lifecycle,
    Persistence, Projection, ProjectionScenario, QueryDecl, QueryError, RecordedEvent, Scenario,
    Spec,
};
use triad_http::{
    AggregateRoute, Api, Problem, QueryRoute, aggregate_routes, exec_problem_for, model_routes,
};
use triad_runtime::{
    ExecError, ExecuteOptions, MemoryStore, NewEvent, ProjectionRunner, Runtime, Store,
};

fn app() -> Router {
    let rt = Arc::new(Runtime::new(&bank::app(), MemoryStore::new()));
    aggregate_routes::<Account, MemoryStore>("/accounts")
        .merge(model_routes())
        .with_state(rt)
}

async fn send_keyed(
    app: &Router,
    uri: &str,
    body: &Value,
    key: &str,
) -> (StatusCode, String, Value) {
    let request = Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/json")
        .header("idempotency-key", key)
        .body(Body::from(body.to_string()))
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
async fn an_idempotency_key_replays_the_stored_result() {
    let app = app();
    let open = json!({"Open": {"owner": "ada", "overdraft_limit_cents": 0}});
    let (status, _, first) = send_keyed(&app, "/accounts/idem-1/commands", &open, "open-ada").await;
    assert_eq!(status, StatusCode::OK, "{first}");
    let (status, _, second) =
        send_keyed(&app, "/accounts/idem-1/commands", &open, "open-ada").await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(second["version"], first["version"]);
    assert_eq!(second["events"], first["events"]);
    let other = json!({"Open": {"owner": "bob", "overdraft_limit_cents": 0}});
    let (status, _, body) = send_keyed(&app, "/accounts/idem-1/commands", &other, "open-ada").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "triad.idempotency_mismatch");
    let (status, _, loaded) = send(&app, "GET", "/accounts/idem-1", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(loaded["version"], 1);
    assert_eq!(loaded["state"]["balance_cents"], 0);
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
async fn a_command_block_route_accepts_the_input_body() {
    let rt = Arc::new(Runtime::new(&bank::app(), MemoryStore::new()));
    let app = Api::new(rt).aggregate::<Account>().build();
    let (status, _, body) = send(
        &app,
        "POST",
        "/accounts/acc-w/open",
        Some(json!({ "owner": "ada", "overdraft_limit_cents": 100 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, _, body) = send(
        &app,
        "POST",
        "/accounts/acc-w/withdraw",
        Some(json!({ "amount_cents": 40 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["state"]["balance_cents"], -40);
    let (status, _, body) = send(
        &app,
        "POST",
        "/accounts/acc-w/withdraw",
        Some(json!({ "amount_cents": 100 })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["code"], "account.insufficient_funds");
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

#[tokio::test]
async fn exec_problem_for_needs_no_turbofish() {
    let rt = Runtime::new(&bank::app(), MemoryStore::new());
    let id = "acc".to_owned();
    rt.execute::<Account>(
        &id,
        &AccountCommand::Open {
            owner: "a".into(),
            overdraft_limit_cents: 0,
        },
        &Ctx::default(),
    )
    .await
    .unwrap();
    let err = rt
        .execute_with::<Account>(
            &id,
            &AccountCommand::Deposit {
                amount_cents: std::num::NonZeroU64::new(1).unwrap(),
            },
            &Ctx::default(),
            ExecuteOptions::at_version(0),
        )
        .await
        .unwrap_err();
    let problem = exec_problem_for(&rt, Account::NAME, &err);
    assert_eq!(problem.code, "triad.conflict");
    assert!(matches!(err, ExecError::Conflict));
}

fn header_app() -> Router {
    let rt = Arc::new(Runtime::new(&bank::app(), MemoryStore::new()));
    AggregateRoute::<Account, MemoryStore>::new("/accounts")
        .authorize(|headers| {
            match headers
                .get("x-tenant")
                .and_then(|value| value.to_str().ok())
                .filter(|value| !value.is_empty())
            {
                Some(tenant) => Ok(triad_http::request_ctx(headers).with_tenant(tenant)),
                None => Err(Problem::new(
                    StatusCode::UNAUTHORIZED,
                    "auth.required",
                    "missing tenant",
                )),
            }
        })
        .map_id(|ctx, raw| Ok(format!("{}:{raw}", ctx.tenant.clone().unwrap_or_default())))
        .build()
        .with_state(rt)
}

async fn send_headers(
    app: &Router,
    method: &str,
    uri: &str,
    body: Option<Value>,
    headers: &[(&str, &str)],
) -> (StatusCode, Value, Option<String>) {
    let mut request = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let request = request
        .header("content-type", "application/json")
        .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let retry = response
        .headers()
        .get("retry-after")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json, retry)
}

#[tokio::test]
async fn authorize_and_map_id_scope_the_aggregate() {
    let app = header_app();
    let open = json!({"Open": {"owner": "ada", "overdraft_limit_cents": 0}});
    let (status, body, _) = send_headers(
        &app,
        "POST",
        "/accounts/acc/commands",
        Some(open.clone()),
        &[],
    )
    .await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("auth.required"))
    );
    let (status, body, _) = send_headers(
        &app,
        "POST",
        "/accounts/acc/commands",
        Some(open),
        &[("x-tenant", "acme")],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["id"], "acme:acc");
    let (status, _, _) =
        send_headers(&app, "GET", "/accounts/acc", None, &[("x-tenant", "other")]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, body, _) =
        send_headers(&app, "GET", "/accounts/acc", None, &[("x-tenant", "acme")]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["state"]["balance_cents"], 0);
}

#[tokio::test]
async fn a_stale_expected_version_is_409_with_retry_after() {
    let app = app();
    let open = json!({"Open": {"owner": "ada", "overdraft_limit_cents": 0}});
    let (status, _, _) =
        send_headers(&app, "POST", "/accounts/acc/commands", Some(open), &[]).await;
    assert_eq!(status, StatusCode::OK);
    let deposit = json!({"Deposit": {"amount_cents": 10}});
    let (status, body, retry) = send_headers(
        &app,
        "POST",
        "/accounts/acc/commands",
        Some(deposit),
        &[("x-expected-version", "0")],
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "triad.conflict");
    assert_eq!(retry.as_deref(), Some("0"));
    let (status, body, _) = send_headers(&app, "GET", "/accounts/acc", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["version"], 1);
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
struct Bomb {
    n: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
enum BombCmd {
    Explode,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
enum BombEvt {
    Ticked,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Nope;

impl std::fmt::Display for Nope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("nope")
    }
}
impl std::error::Error for Nope {}
impl DomainError for Nope {
    fn code(&self) -> &'static str {
        "bomb.nope"
    }
}

impl Aggregate for Bomb {
    const NAME: &'static str = "Bomb";
    type Id = String;
    type Command = BombCmd;
    type Event = BombEvt;
    type Error = Nope;
    fn initial() -> Self {
        Self::default()
    }
    fn decide(&self, _: &BombCmd, _: &Ctx) -> Result<Vec<BombEvt>, Nope> {
        panic!("decide blew up");
    }
    fn evolve(&mut self, _: &BombEvt) {}
    fn declaration() -> Declaration {
        Declaration::new()
            .command(CommandDecl::new("Explode").emits(["Ticked"]))
            .event(EventDecl::new("Ticked"))
            .error(ErrorDecl::new("bomb.nope"))
    }
}

impl Spec for Bomb {
    fn scenarios() -> Vec<Scenario<Self>> {
        Vec::new()
    }
}

#[tokio::test]
async fn a_panic_in_decide_is_a_problem_not_a_dropped_connection() {
    let rt = Arc::new(Runtime::new(
        &App::new("bombs").aggregate::<Bomb>(Persistence::EventSourced),
        MemoryStore::new(),
    ));
    let app = aggregate_routes::<Bomb, MemoryStore>("/bombs").with_state(Arc::clone(&rt));
    let (status, body, _) = send_headers(
        &app,
        "POST",
        "/bombs/b1/commands",
        Some(json!("Explode")),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{body}");
    assert_eq!(body["code"], "triad.internal");
    assert_eq!(body["detail"], "internal error; see the server log");
    assert_eq!(rt.load::<Bomb>(&"b1".to_owned()).await.unwrap().version, 0);
}

fn api(dashboard: bool) -> Router {
    let rt = Arc::new(Runtime::new(&bank::app(), MemoryStore::new()));
    let api = triad_http::Api::new(rt)
        .aggregate::<Account>()
        .info("Bank", "1.2.3");
    assert_eq!(
        api.mounted(),
        [("Account".to_owned(), "/accounts".to_owned())]
    );
    if dashboard { api.dev_dashboard() } else { api }.build()
}

#[tokio::test]
async fn api_mounts_default_paths_model_and_openapi() {
    let app = api(false);
    let open = json!({"Open": {"owner": "alice", "overdraft_limit_cents": 0}});
    let (status, _, body) = send(&app, "POST", "/accounts/a1/commands", Some(open)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, _, model) = send(&app, "GET", "/model", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(model["aggregates"][0]["name"], "Account");
    let (status, _, doc) = send(&app, "GET", "/openapi.json", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(doc["openapi"], "3.1.0");
    assert_eq!(doc["info"]["title"], "Bank");
    assert_eq!(doc["info"]["version"], "1.2.3");
    assert!(doc["paths"]["/accounts/{id}/commands"]["post"].is_object());
    // The dashboard is opt-in.
    let (status, _, _) = send(&app, "GET", "/_triad", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn dev_dashboard_shows_streams_and_the_log() {
    let app = api(true);
    for body in [
        json!({"Open": {"owner": "alice", "overdraft_limit_cents": 0}}),
        json!({"Deposit": {"amount_cents": 500}}),
    ] {
        let (status, _, out) = send(&app, "POST", "/accounts/a1/commands", Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{out}");
    }
    let request = Request::builder()
        .uri("/_triad")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let html = response.into_body().collect().await.unwrap().to_bytes();
    let html = String::from_utf8_lossy(&html);
    assert!(html.contains("triad dev dashboard"));
    assert!(
        !html.contains("<script>"),
        "no inline script: a web app's `script-src 'self'` policy would block it"
    );
    assert!(
        html.contains("Components"),
        "the gallery tab, shown when the app has one"
    );
    let request = Request::builder()
        .uri("/_triad/dashboard.js")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let script = response.into_body().collect().await.unwrap().to_bytes();
    let script = String::from_utf8_lossy(&script);
    assert!(
        script.contains("waiting at position"),
        "the log tab should be able to show a reader stopped on a gap"
    );
    assert!(script.contains("projection lag"));

    let (_, _, routes) = send(&app, "GET", "/_triad/routes", None).await;
    assert_eq!(
        routes,
        json!([{"aggregate": "Account", "base": "/accounts"}])
    );

    let (status, _, stream) = send(&app, "GET", "/_triad/streams/Account/a1", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(stream["version"], 2);
    assert_eq!(stream["events"][1]["event_type"], "Deposited");
    assert_eq!(
        stream["events"][1]["payload"]["Deposited"]["amount_cents"],
        500
    );

    let (_, _, log) = send(&app, "GET", "/_triad/log?after=1&limit=10", None).await;
    let records = log["records"].as_array().unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["position"], 2);
    assert_eq!(records[0]["stream_id"], "a1");
    assert_eq!(log["head"], 2);
    assert_eq!(log["position"], 2);
    assert_eq!(log["lag"], 0);
    assert!(log["waiting_at"].is_null());
    assert!(log["waiting_ms"].is_null());

    let records = stream["records"].as_array().unwrap();
    assert_eq!(records.len(), 2, "the stream's log records, with positions");
    assert_eq!(records[1]["position"], 2);
    assert_eq!(records[1]["stream_version"], 2);
    assert_eq!(stream["truncated"], false);
    assert!(stream["waiting_at"].is_null(), "{stream}");
    assert!(stream["waiting_ms"].is_null(), "{stream}");

    let (status, _, streams) = send(&app, "GET", "/_triad/streams", None).await;
    assert_eq!(status, StatusCode::OK, "{streams}");
    assert_eq!(streams["head"], 2);
    assert_eq!(streams["aggregates"][0]["truncated"], false);
    assert_eq!(streams["aggregates"][0]["name"], "Account");
    assert_eq!(streams["aggregates"][0]["persistence"], "event_sourced");
    let listed = &streams["aggregates"][0]["streams"];
    assert_eq!(listed.as_array().unwrap().len(), 1, "{streams}");
    assert_eq!(listed[0]["id"], "a1");
    assert_eq!(listed[0]["version"], 2);
    assert!(
        listed[0]["updated_at_ms"].as_i64().unwrap() > 0,
        "{streams}"
    );
    assert_eq!(listed[0]["last_event"], "Deposited");
    assert_eq!(listed[0]["position"], 2);

    let (status, ct, _) = send(&app, "GET", "/_triad/streams/Nope/a1", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(ct, "application/problem+json");
}

/// One filtered page is 500 rows. A longer stream still returns every record, and its version
/// comes from the stream, not from the last row of the first page.
#[tokio::test]
async fn a_stream_longer_than_one_page_keeps_every_record_and_its_version() {
    let store = Arc::new(MemoryStore::new());
    let rt = Arc::new(Runtime::new(&bank::app(), Arc::clone(&store)));
    let app = triad_http::Api::new(Arc::clone(&rt))
        .aggregate::<Account>()
        .dev_dashboard()
        .build();
    rt.execute::<Account>(
        &"long".to_owned(),
        &AccountCommand::Open {
            owner: "ada".into(),
            overdraft_limit_cents: 0,
        },
        &Ctx::new(0),
    )
    .await
    .unwrap();
    let deposit = AccountCommand::Deposit {
        amount_cents: std::num::NonZeroU64::new(1).unwrap(),
    };
    for _ in 0..500 {
        rt.execute::<Account>(&"long".to_owned(), &deposit, &Ctx::new(0))
            .await
            .unwrap();
    }

    let (status, _, stream) = send(&app, "GET", "/_triad/streams/Account/long", None).await;
    assert_eq!(status, StatusCode::OK, "{stream}");
    assert_eq!(stream["version"], 501, "{stream}");
    assert_eq!(stream["truncated"], false, "{stream}");
    assert!(stream["waiting_at"].is_null(), "{stream}");
    let records = stream["records"].as_array().unwrap();
    assert_eq!(records.len(), 501, "both pages, not a single page of 500");
    assert_eq!(records[0]["stream_version"], 1);
    assert_eq!(records[500]["stream_version"], 501);
    assert_eq!(stream["events"].as_array().unwrap().len(), 501);
    assert_eq!(stream["events"][500]["event_type"], "Deposited");
}

/// The timeline stops at 5,000 records and says so. The version is still the stream's.
#[tokio::test]
async fn a_stream_past_the_record_cap_says_it_was_cut() {
    let store = Arc::new(MemoryStore::new());
    let events: Vec<triad_runtime::NewEvent> = (1..=5_001)
        .map(|n| triad_runtime::NewEvent {
            event_type: "Deposited".into(),
            payload: json!({ "Deposited": { "amount_cents": n } }),
        })
        .collect();
    Store::append_events(store.as_ref(), "Account", "cap", 0, &events)
        .await
        .unwrap();
    let app = triad_http::Api::new(Arc::new(Runtime::new(&bank::app(), Arc::clone(&store))))
        .aggregate::<Account>()
        .dev_dashboard()
        .build();
    let (status, _, stream) = send(&app, "GET", "/_triad/streams/Account/cap", None).await;
    assert_eq!(status, StatusCode::OK, "{stream}");
    assert_eq!(stream["version"], 5_001, "{stream}");
    assert_eq!(stream["truncated"], true, "{stream}");
    assert_eq!(stream["records"].as_array().unwrap().len(), 5_000);
    assert_eq!(stream["events"].as_array().unwrap().len(), 5_000);
    assert_eq!(stream["records"][4_999]["stream_version"], 5_000);
}

#[tokio::test]
async fn dev_dashboard_traces_an_event_through_its_causes_and_effects() {
    let rt = Arc::new(Runtime::new(&bank::app(), MemoryStore::new()));
    let app = triad_http::Api::new(Arc::clone(&rt))
        .aggregate::<Account>()
        .dev_dashboard()
        .build();
    let open = json!({"Open": {"owner": "alice", "overdraft_limit_cents": 0}});
    let (status, _, out) = send(&app, "POST", "/accounts/a1/commands", Some(open)).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    let (_, _, log) = send(&app, "GET", "/_triad/log", None).await;
    let opened = log["records"][0]["event_id"].as_str().unwrap().to_owned();
    // What a process does: a command caused by an event, sent as the process.
    let mut ctx = Ctx::new(0);
    ctx.actor = Some("process:welcome".into());
    ctx.causation_id = Some(opened);
    rt.execute::<Account>(
        &"a1".to_owned(),
        &AccountCommand::Deposit {
            amount_cents: std::num::NonZeroU64::new(100).unwrap(),
        },
        &ctx,
    )
    .await
    .unwrap();
    // An unrelated event is not in the chain.
    let open = json!({"Open": {"owner": "bob", "overdraft_limit_cents": 0}});
    send(&app, "POST", "/accounts/b1/commands", Some(open)).await;

    let (status, _, trace) = send(&app, "GET", "/_triad/trace/2", None).await;
    assert_eq!(status, StatusCode::OK, "{trace}");
    assert_eq!(trace["root"], 1);
    assert_eq!(trace["complete"], true);
    let events = trace["events"].as_array().unwrap();
    assert_eq!(events.len(), 2, "{trace}");
    assert_eq!(events[0]["event_type"], "Opened");
    assert_eq!(events[0]["depth"], 0);
    assert_eq!(events[0]["commands"], json!(["Account.Open"]));
    assert!(events[0]["process"].is_null());
    assert_eq!(events[1]["depth"], 1);
    assert_eq!(events[1]["focus"], true);
    assert_eq!(events[1]["process"], "welcome");
    assert_eq!(events[1]["commands"], json!(["Account.Deposit"]));
    assert!(events[1]["projections"].is_array());

    let (status, ct, _) = send(&app, "GET", "/_triad/trace/9", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(ct, "application/problem+json");
}

#[tokio::test]
async fn dev_dashboard_serves_catalog_source_and_nothing_else() {
    let app = api(true);
    let (status, _, model) = send(&app, "GET", "/_triad/model", None).await;
    assert_eq!(status, StatusCode::OK);
    let at = model["aggregates"][0]["scenarios"][0]["source"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(at.starts_with("examples/bank/"), "{at}");
    // Tests run in crates/triad-http; the route finds the file from the workspace root.
    let (status, _, source) = send(&app, "GET", &format!("/_triad/source?at={at}"), None).await;
    assert_eq!(status, StatusCode::OK, "{source}");
    assert!(source["code"].as_str().unwrap().contains("scenario("));
    assert!(
        source["html"]
            .as_str()
            .unwrap()
            .contains("<span class=\"hl-s\">")
    );
    assert!(source["start"].as_u64() <= source["line"].as_u64());
    for at in ["Cargo.toml:1", "/etc/passwd:1", "../x.rs:1"] {
        let (status, _, body) = send(&app, "GET", &format!("/_triad/source?at={at}"), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{at}: {body}");
        assert_eq!(body["code"], "triad.not_found");
    }
}

#[tokio::test]
async fn dev_dashboard_has_one_guide_and_no_dead_app_links() {
    let app = api(true);
    let request = Request::builder()
        .uri("/_triad")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let html = String::from_utf8_lossy(&response.into_body().collect().await.unwrap().to_bytes())
        .into_owned();
    assert!(html.contains("data-tab=\"guide\""));
    assert!(html.contains("href=\"/_triad/x/guide\""));
    assert!(
        !html.contains("data-tab=\"tour\""),
        "guide and tour are one entry"
    );
    assert!(!html.contains("__SHELL"), "the shell is rendered in");
    assert!(html.contains(r#"<div class="xchrome"><header class="top">"#));
    assert!(html.contains(r#"<nav class="crumbs" aria-label="Breadcrumb" id="crumbs">"#));
    assert!(html.contains(r#"data-tab="streams" href="/_triad#streams""#));
    assert!(
        !html.contains("Storefront"),
        "a plain app has no storefront link"
    );
    assert!(
        !html.contains("Back office"),
        "a plain app has no back office link"
    );
    assert!(!html.contains("aria-label=\"App\""));

    let request = Request::builder()
        .uri("/_triad/dashboard.js")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let script = String::from_utf8_lossy(&response.into_body().collect().await.unwrap().to_bytes())
        .into_owned();
    assert!(script.contains("redirectWalkthrough"));

    let request = Request::builder()
        .uri("/_triad/x/guide")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let guide = String::from_utf8_lossy(&response.into_body().collect().await.unwrap().to_bytes())
        .into_owned();
    assert!(guide.contains("How this app works"));
    assert!(guide.contains("Account at /accounts"), "{guide}");
    assert!(guide.contains("id=\"guide\""));
    assert!(guide.contains("id=\"tour\""));
    assert!(guide.contains("aria-label=\"Explorer\""));
    assert!(guide.contains("aria-current=\"page\""));
    assert!(!guide.contains("Storefront"));
    // The same shell as `/_triad`: one header component, and the trail starts at Explorer.
    assert_eq!(
        shell_header(&guide)
            .replace("/_triad#", "/_triad/x/")
            .replace(r#" aria-current="page""#, ""),
        shell_header(&html).replace("/_triad#", "/_triad/x/"),
        "the server pages and the hash explorer share one header"
    );
    assert!(guide.contains(r#"<a class="lk" href="/_triad/x/guide">Explorer</a><span class="sep" aria-hidden="true">/</span><span class="cur" aria-current="page">Guide</span>"#), "{guide}");

    let request = Request::builder()
        .uri("/_triad/x/streams")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let streams =
        String::from_utf8_lossy(&response.into_body().collect().await.unwrap().to_bytes())
            .into_owned();
    assert!(streams.contains("href=\"/_triad/x/guide\""));
    assert!(!streams.contains("Storefront"));
}

/// The explorer's `<header class="top">`, from any page that renders the shared shell.
fn shell_header(html: &str) -> String {
    let start = html
        .find(r#"<header class="top">"#)
        .expect("the shell header");
    let end = start + html[start..].find("</header>").expect("end of header");
    html[start..end].to_owned()
}

#[tokio::test]
async fn dev_dashboard_shows_only_the_links_it_was_given() {
    let rt = Arc::new(Runtime::new(&bank::app(), MemoryStore::new()));
    let app = Api::new(rt)
        .aggregate::<Account>()
        .dev_dashboard()
        .dashboard_link("/", "Storefront")
        .dashboard_link("/admin", "Back office")
        .dashboard_link("https://evil.example", "Off site")
        .dashboard_link("//evil.example", "Protocol relative")
        .walkthrough("/_triad/tour")
        .build();

    let request = Request::builder()
        .uri("/_triad")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let html = String::from_utf8_lossy(&response.into_body().collect().await.unwrap().to_bytes())
        .into_owned();
    assert!(html.contains("href=\"/_triad/tour\""));
    assert!(html.contains(">Storefront<"));
    assert!(html.contains(">Back office<"));
    assert!(!html.contains("evil.example"), "{html}");
    assert!(!html.contains("data-tab=\"tour\""));

    let request = Request::builder()
        .uri("/_triad/x/guide")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        response
            .headers()
            .get("location")
            .and_then(|value| value.to_str().ok()),
        Some("/_triad/tour")
    );

    let request = Request::builder()
        .uri("/_triad/x/streams")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let streams =
        String::from_utf8_lossy(&response.into_body().collect().await.unwrap().to_bytes())
            .into_owned();
    assert!(streams.contains("href=\"/_triad/tour\""));
    assert!(streams.contains(">Storefront<"));
    assert!(streams.contains(">Back office<"));
    assert!(!streams.contains("evil.example"));
}

#[tokio::test]
async fn dev_dashboard_draws_the_flow() {
    let app = api(true);
    let request = Request::builder()
        .uri("/_triad/flow.svg?on=decide,log")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "image/svg+xml");
    let svg = response.into_body().collect().await.unwrap().to_bytes();
    let svg = String::from_utf8_lossy(&svg);
    assert!(svg.contains("<style>"));
    assert!(svg.contains("data-stage=\"log\" class=\"flow-stage flow-on\""));
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
struct LabelRow {
    label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
struct TitleRow {
    title: String,
}

fn noted() -> NewEvent {
    NewEvent {
        event_type: "Noted".into(),
        payload: json!({ "Noted": {} }),
    }
}

impl Projection for LabelRow {
    const NAME: &'static str = "HttpShape";
    fn reads() -> &'static [&'static str] {
        &["Item.Noted"]
    }
    fn key(record: &RecordedEvent) -> Option<String> {
        Some(record.stream_id.clone())
    }
    fn apply(_row: Option<Self>, _record: &RecordedEvent) -> Result<Option<Self>, String> {
        Ok(Some(Self {
            label: "old".into(),
        }))
    }
    fn scenarios() -> Vec<ProjectionScenario<Self>> {
        Vec::new()
    }
}

impl Projection for TitleRow {
    const NAME: &'static str = "HttpShape";
    const VERSION: u32 = 2;
    fn reads() -> &'static [&'static str] {
        &["Item.Noted"]
    }
    fn key(record: &RecordedEvent) -> Option<String> {
        Some(record.stream_id.clone())
    }
    fn apply(_row: Option<Self>, _record: &RecordedEvent) -> Result<Option<Self>, String> {
        Ok(Some(Self {
            title: "new".into(),
        }))
    }
    fn scenarios() -> Vec<ProjectionScenario<Self>> {
        Vec::new()
    }
}

fn shape_query_v1() -> QueryDecl {
    QueryDecl::new("Shape")
        .param("id")
        .by_key("id")
        .route("/shapes/{id}")
        .select::<LabelRow, Value, _>(|rows, params| {
            let id = params["id"].as_str().unwrap_or("");
            rows.get(id)
                .map(|row| json!({ "label": row.label }))
                .ok_or(QueryError::NotFound)
        })
}

fn shape_query_v2() -> QueryDecl {
    QueryDecl::new("Shape")
        .param("id")
        .by_key("id")
        .route("/shapes/{id}")
        .select::<TitleRow, Value, _>(|rows, params| {
            let id = params["id"].as_str().unwrap_or("");
            rows.get(id)
                .map(|row| json!({ "title": row.title }))
                .ok_or(QueryError::NotFound)
        })
}

fn shape_app(version: u32) -> App {
    if version == 1 {
        App::new("http-shape")
            .projection::<LabelRow>(Lifecycle::Background)
            .query(shape_query_v1())
    } else {
        App::new("http-shape")
            .projection::<TitleRow>(Lifecycle::Background)
            .query(shape_query_v2())
    }
}

#[tokio::test]
async fn a_get_query_fails_closed_while_a_new_version_is_rebuilding() {
    let store = Arc::new(MemoryStore::new());
    store
        .append_events("Item", "a", 0, &[noted(), noted()])
        .await
        .unwrap();
    let v1 = Arc::new(Runtime::new(&shape_app(1), Arc::clone(&store)));
    ProjectionRunner::new(&shape_app(1), Arc::clone(&store))
        .catch_up()
        .await
        .unwrap();
    let before = Api::new(Arc::clone(&v1)).query("Shape").build();
    let (status, _, body) = send(&before, "GET", "/shapes/a", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["label"], "old");

    let unmounted = Api::new(Arc::clone(&v1)).build();
    let (status, _, _) = send(&unmounted, "GET", "/shapes/a", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let v2 = Arc::new(Runtime::new(&shape_app(2), Arc::clone(&store)));
    let runner = ProjectionRunner::new(&shape_app(2), Arc::clone(&store)).batch_size(1);
    let step = runner.step("HttpShape").await.unwrap();
    assert!(
        !step.active,
        "version 2 must not be serving after one batch"
    );
    let during = Api::new(Arc::clone(&v2)).query("Shape").build();
    let (status, _, body) = send(&during, "GET", "/shapes/a", None).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body["code"], "triad.projection_rebuilding");

    runner.catch_up().await.unwrap();
    let after = Api::new(v2).query("Shape").build();
    let (status, _, body) = send(&after, "GET", "/shapes/a", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["title"], "new");
}

#[tokio::test]
async fn projections_endpoint_lists_position_lag_and_stale_versions() {
    let store = Arc::new(MemoryStore::new());
    store
        .append_events("Item", "a", 0, &[noted()])
        .await
        .unwrap();
    store
        .append_events("Item", "b", 0, &[noted()])
        .await
        .unwrap();
    ProjectionRunner::new(&shape_app(1), Arc::clone(&store))
        .catch_up()
        .await
        .unwrap();
    ProjectionRunner::new(&shape_app(2), Arc::clone(&store))
        .catch_up()
        .await
        .unwrap();
    let runtime = Arc::new(Runtime::new(&shape_app(2), store));
    let app = Api::new(runtime).dev_dashboard().build();
    let (status, _, body) = send(&app, "GET", "/_triad/projections/HttpShape/rows", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["version"], 2, "the active version: {body}");
    assert_eq!(body["rows"][0]["key"], "a");
    assert_eq!(body["rows"][0]["row"]["title"], "new");
    let (_, _, old) = send(
        &app,
        "GET",
        "/_triad/projections/HttpShape/rows?version=1",
        None,
    )
    .await;
    assert_eq!(old["rows"][0]["row"]["label"], "old", "{old}");
    // Keyset pages in key order: a full page names the key to read after.
    let (_, _, page) = send(
        &app,
        "GET",
        "/_triad/projections/HttpShape/rows?limit=1",
        None,
    )
    .await;
    assert_eq!(page["rows"].as_array().unwrap().len(), 1, "{page}");
    assert_eq!(page["next_after"], "a", "{page}");
    let (_, _, next) = send(
        &app,
        "GET",
        "/_triad/projections/HttpShape/rows?limit=1&after=a",
        None,
    )
    .await;
    assert_eq!(next["rows"][0]["key"], "b", "{next}");
    let (_, _, all) = send(&app, "GET", "/_triad/projections/HttpShape/rows", None).await;
    assert_eq!(all["rows"].as_array().unwrap().len(), 2, "{all}");
    assert!(
        all["next_after"].is_null(),
        "a short page is the last: {all}"
    );
    let (_, _, none) = send(
        &app,
        "GET",
        "/_triad/projections/HttpShape/rows?q=nothing-like-this",
        None,
    )
    .await;
    assert_eq!(none["rows"].as_array().unwrap().len(), 0, "{none}");
    let (status, _, _) = send(&app, "GET", "/_triad/projections/Nope/rows", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, body) = send(&app, "GET", "/_triad/projections", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let rows = body.as_array().expect("a list");
    assert!(rows.len() >= 2, "{body}");
    let current = rows
        .iter()
        .find(|row| row["name"] == "HttpShape" && row["version"] == 2)
        .expect("version 2");
    assert_eq!(current["active"], true);
    assert!(current["position"].as_u64().unwrap() >= 1);
    assert_eq!(current["lag"], 0);
    assert!(!current["holder"].as_str().unwrap().is_empty());
    assert!(current["set_aside"].as_array().unwrap().is_empty());
    assert!(!current["storage"].as_str().unwrap().is_empty());
    let stale = current["stale_versions"].as_array().unwrap();
    assert!(
        stale.iter().any(|version| version.as_u64() == Some(1)),
        "{body}"
    );
    let previous = rows
        .iter()
        .find(|row| row["name"] == "HttpShape" && row["version"] == 1)
        .expect("version 1");
    assert!(
        previous["stale_versions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|version| version.as_u64() != Some(2)),
        "a newer rebuild is not leftover: {body}"
    );
    assert!(
        rows.iter()
            .any(|row| row["name"] == "HttpShape" && row["version"] == 1 && row["active"] == false),
        "{body}"
    );
}

#[tokio::test]
async fn a_mounted_query_uses_its_authorize_and_scope_hooks() {
    let store = Arc::new(MemoryStore::new());
    store
        .append_events("Item", "acme/a", 0, &[noted()])
        .await
        .unwrap();
    ProjectionRunner::new(&shape_app(1), Arc::clone(&store))
        .catch_up()
        .await
        .unwrap();
    let runtime = Arc::new(Runtime::new(&shape_app(1), store));
    let denied = Api::new(Arc::clone(&runtime))
        .query_route(QueryRoute::new("Shape").authorize(|_| {
            Err(Problem::new(
                StatusCode::UNAUTHORIZED,
                "auth.required",
                "sign in",
            ))
        }))
        .build();
    let (status, _, body) = send(&denied, "GET", "/shapes/a", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert_eq!(body["code"], "auth.required");

    let scoped = Api::new(runtime)
        .query_route(QueryRoute::new("Shape").scope(|headers, params| {
            let tenant = headers
                .get("x-tenant")
                .and_then(|value| value.to_str().ok())
                .unwrap_or("");
            let id = params
                .get("id")
                .and_then(|value| value.as_str())
                .unwrap_or("");
            params.insert("id".into(), json!(format!("{tenant}/{id}")));
            Ok(())
        }))
        .build();
    let request = Request::builder()
        .method("GET")
        .uri("/shapes/a")
        .header("x-tenant", "acme")
        .body(Body::empty())
        .unwrap();
    let response = scoped.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["label"], "old");
}

#[tokio::test]
async fn dev_dashboard_reads_a_stream_longer_than_one_log_page() {
    let app = api(true);
    let open = json!({"Open": {"owner": "alice", "overdraft_limit_cents": 0}});
    let (status, _, out) = send(&app, "POST", "/accounts/long/commands", Some(open)).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    for _ in 1..600 {
        let deposit = json!({"Deposit": {"amount_cents": 1}});
        let (status, _, out) = send(&app, "POST", "/accounts/long/commands", Some(deposit)).await;
        assert_eq!(status, StatusCode::OK, "{out}");
    }
    let (status, _, body) = send(&app, "GET", "/_triad/streams/Account/long", None).await;
    assert_eq!(status, StatusCode::OK);
    let records = body["records"].as_array().unwrap();
    assert_eq!(records.len(), 600, "every record, across two log pages");
    assert_eq!(records[599]["position"], 600);
    let (_, _, streams) = send(&app, "GET", "/_triad/streams", None).await;
    assert_eq!(
        streams["aggregates"][0]["streams"][0]["version"], 600,
        "{streams}"
    );
}
