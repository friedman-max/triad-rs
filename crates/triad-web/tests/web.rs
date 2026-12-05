//! The web adapter end to end over the bank example: pages, forms, live updates, security.

use std::num::NonZeroU64;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use bank::{Account, AccountCommand, Status};
use http_body_util::BodyExt as _;
use sha2::{Digest as _, Sha256};
use tower::ServiceExt as _;
use triad_core::Ctx;
use triad_http::{Problem, QueryRoute};
use triad_runtime::{
    MemoryStore, OutboxMessage, ProjectionRunner, Runtime, Store, StoreError, StoredEvent,
};
use triad_web::prelude::*;
use triad_web::{WebApp, assets};

fn account(view: View<'_, Account>) -> Markup {
    let state = view.state;
    html! {
        p.balance { "Balance: " (state.balance_cents) }
        @if state.status == Status::New {
            (CommandForm::new::<Account>(view.id, "Open").render(html! {
                input name="owner" required;
                input name="overdraft_limit_cents" type="number" value="0";
                button { "Open" }
            }))
        } @else {
            (CommandForm::new::<Account>(view.id, "Deposit").render(html! {
                input name="amount_cents" type="number" min="1";
                button { "Deposit" }
            }))
        }
    }
}

fn web() -> WebApp<MemoryStore> {
    let runtime = Arc::new(Runtime::new(&bank::app(), MemoryStore::new()));
    let open = Account {
        status: Status::Open,
        ..Account::default()
    };
    WebApp::new(runtime).feature(
        Feature::new(account)
            .example("new", Account::default())
            .example("open", open),
    )
}

fn form(uri: &str, body: &str) -> Request<Body> {
    Request::post(uri)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header("datastar-request", "true")
        .body(Body::from(body.to_owned()))
        .unwrap()
}

async fn send(app: &Router, request: Request<Body>) -> (StatusCode, String) {
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

#[test]
fn the_vendored_datastar_bundle_matches_its_checksum() {
    let bytes = include_bytes!("../assets/datastar-1.0.4.js");
    let digest = Sha256::digest(bytes);
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, assets::DATASTAR_SHA256);
}

#[test]
fn every_form_matches_the_catalog() {
    assert_eq!(web().check_forms(), []);
}

#[tokio::test]
async fn the_page_renders_the_view_inside_a_live_region() {
    let app = web().build();
    let (status, html) = send(
        &app,
        Request::get("/accounts/a1").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        html.contains(r#"data-init="@get('/accounts/a1/live')""#),
        "{html}"
    );
    assert!(
        html.contains(r#"<div id="account-a1" class="triad-view" data-version="0">"#),
        "{html}"
    );
    assert!(html.contains(r#"data-triad-command="Account.Open""#));
    let response = app
        .clone()
        .oneshot(Request::get("/accounts/a1").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let csp = response.headers()[header::CONTENT_SECURITY_POLICY]
        .to_str()
        .unwrap();
    assert!(csp.contains("script-src 'self' 'unsafe-eval'"));
}

#[tokio::test]
async fn a_form_runs_its_command_and_patches_the_view() {
    let app = web().build();
    let (status, sse) = send(
        &app,
        form(
            "/accounts/a1/commands/Open",
            "owner=ada&overdraft_limit_cents=0&_triad_key=k1",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        sse.starts_with("event: datastar-patch-elements\ndata: mode replace\n"),
        "{sse}"
    );
    assert!(sse.contains("data-version=\"1\""), "{sse}");
    assert!(
        sse.contains("Account.Deposit"),
        "the open account shows the deposit form: {sse}"
    );

    // The same key again (a double click) runs once.
    let (_, again) = send(
        &app,
        form(
            "/accounts/a1/commands/Open",
            "owner=ada&overdraft_limit_cents=0&_triad_key=k1",
        ),
    )
    .await;
    assert!(again.contains("data-version=\"1\""), "{again}");
}

#[tokio::test]
async fn a_rejected_command_shows_its_message_in_the_form() {
    let app = web().build();
    let (_, sse) = send(
        &app,
        form(
            "/accounts/a1/commands/Deposit",
            "amount_cents=5&_triad_key=k",
        ),
    )
    .await;
    assert!(
        sse.contains(r#"<p id="account-a1-deposit-error" class="triad-error""#),
        "{sse}"
    );
    assert!(
        sse.contains("account.not_open"),
        "debug builds show the code: {sse}"
    );
    assert!(
        sse.contains(r#"id="account-a1-deposit-key""#),
        "a fresh key is sent: {sse}"
    );
}

#[tokio::test]
async fn a_bad_field_is_explained_in_debug_builds() {
    let app = web().build();
    let (status, sse) = send(&app, form("/accounts/a1/commands/Deposit", "amount=5")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(sse.contains("This form could not be sent."), "{sse}");
    assert!(sse.contains("did you mean `amount_cents`?"), "{sse}");
}

#[tokio::test]
async fn commands_need_a_same_site_datastar_request() {
    let app = web().build();
    let request = Request::post("/accounts/a1/commands/Open")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from("owner=ada&overdraft_limit_cents=0"))
        .unwrap();
    let (status, _) = send(&app, request).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn assets_are_served_compressed_and_cached() {
    let app = web().build();
    let response = app
        .clone()
        .oneshot(
            Request::get(assets::DATASTAR_PATH)
                .header(header::ACCEPT_ENCODING, "gzip")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_ENCODING], "gzip");
    assert!(
        response.headers()[header::CACHE_CONTROL]
            .to_str()
            .unwrap()
            .contains("immutable")
    );
}

#[tokio::test]
async fn a_live_view_receives_changes_made_elsewhere() {
    let app = web().build();
    let response = app
        .clone()
        .oneshot(
            Request::get("/accounts/a1/live")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "text/event-stream"
    );
    let mut body = response.into_body();
    let first = next_text(&mut body).await;
    assert!(first.contains("data-version=\"0\""), "{first}");

    send(
        &app,
        form(
            "/accounts/a1/commands/Open",
            "owner=ada&overdraft_limit_cents=0",
        ),
    )
    .await;
    let update = next_text(&mut body).await;
    assert!(update.contains("data-version=\"1\""), "{update}");
}

#[tokio::test]
async fn an_open_live_stream_does_not_block_shutdown() {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    let web = web();
    let shutdown = web.shutdown_handle();
    let stop = shutdown.clone();
    let app = web.build();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move { stop.cancelled().await })
            .await
            .unwrap();
    });

    let mut client = tokio::net::TcpStream::connect(addr).await.unwrap();
    client
        .write_all(
            b"GET /accounts/a1/live HTTP/1.1\r\nHost: localhost\r\nConnection: keep-alive\r\n\r\n",
        )
        .await
        .unwrap();
    let mut buf = vec![0_u8; 8192];
    let n = tokio::time::timeout(Duration::from_secs(2), client.read(&mut buf))
        .await
        .expect("the live stream sends the current view")
        .unwrap();
    let text = String::from_utf8_lossy(&buf[..n]);
    assert!(
        text.contains("data-version") || text.contains("text/event-stream"),
        "{text}"
    );

    // The socket stays open, the way a browser tab does.
    let reader = tokio::spawn(async move {
        let mut buf = [0_u8; 1024];
        loop {
            match client.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
    });
    shutdown.trigger();
    tokio::time::timeout(Duration::from_secs(2), server)
        .await
        .expect("serve returned while the live stream was still open")
        .unwrap();
    tokio::time::timeout(Duration::from_secs(2), reader)
        .await
        .expect("the server closed the live stream")
        .unwrap();
}

#[tokio::test]
async fn an_open_live_query_does_not_block_shutdown() {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    let runtime = Arc::new(Runtime::new(&bank::app(), MemoryStore::new()));
    let web = WebApp::new(runtime).live_query(QueryRoute::new("Balance"));
    let shutdown = web.shutdown_handle();
    let stop = shutdown.clone();
    let app = web.build();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move { stop.cancelled().await })
            .await
            .unwrap();
    });

    let mut client = tokio::net::TcpStream::connect(addr).await.unwrap();
    client
        .write_all(
            b"GET /accounts/a1/balance/live HTTP/1.1\r\nHost: localhost\r\nConnection: keep-alive\r\n\r\n",
        )
        .await
        .unwrap();
    let mut buf = vec![0_u8; 8192];
    let n = tokio::time::timeout(Duration::from_secs(2), client.read(&mut buf))
        .await
        .expect("the live query sends the current answer")
        .unwrap();
    let text = String::from_utf8_lossy(&buf[..n]);
    assert!(
        text.contains("text/event-stream") || text.contains("not found"),
        "{text}"
    );

    let reader = tokio::spawn(async move {
        let mut buf = [0_u8; 1024];
        loop {
            match client.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
    });
    shutdown.trigger();
    tokio::time::timeout(Duration::from_secs(2), server)
        .await
        .expect("serve returned while the live query was still open")
        .unwrap();
    tokio::time::timeout(Duration::from_secs(2), reader)
        .await
        .expect("the server closed the live query")
        .unwrap();
}

#[tokio::test]
async fn the_page_declares_an_empty_icon_and_an_app_may_serve_its_own() {
    use axum::routing::get;

    let app = web().build();
    let (_, html) = send(
        &app,
        Request::get("/accounts/a1").body(Body::empty()).unwrap(),
    )
    .await;
    assert!(html.contains("rel=\"icon\" href=\"data:,\""), "{html}");

    let runtime = Arc::new(Runtime::new(&bank::app(), MemoryStore::new()));
    let custom = WebApp::new(runtime)
        .feature(Feature::new(account))
        .merge(Router::new().route("/favicon.ico", get(|| async { "ico" })))
        .build();
    let (status, body) = send(
        &custom,
        Request::get("/favicon.ico").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "ico");
}

#[tokio::test]
async fn authorize_refuses_the_page_and_the_command() {
    let runtime = Arc::new(Runtime::new(&bank::app(), MemoryStore::new()));
    let app = WebApp::new(runtime)
        .feature(Feature::new(account).authorize(|_| Err(Denied::forbidden("not allowed"))))
        .build();
    let (status, html) = send(
        &app,
        Request::get("/accounts/a1").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(html.contains("not allowed"), "{html}");
    let (_, sse) = send(
        &app,
        form(
            "/accounts/a1/commands/Open",
            "owner=ada&overdraft_limit_cents=0",
        ),
    )
    .await;
    assert!(sse.contains("not allowed"), "{sse}");
}

/// `append_events` always conflicts, so the form's retries end in `triad.conflict`.
struct AlwaysConflict;

impl Store for AlwaysConflict {
    async fn load_events(&self, _: &str, _: &str) -> Result<Vec<StoredEvent>, StoreError> {
        Ok(Vec::new())
    }
    async fn append_events(
        &self,
        _: &str,
        _: &str,
        expected_version: u64,
        _: &[triad_runtime::NewEvent],
    ) -> Result<u64, StoreError> {
        Err(StoreError::Conflict {
            expected: expected_version,
        })
    }
    async fn load_state(
        &self,
        _: &str,
        _: &str,
    ) -> Result<Option<(u64, serde_json::Value)>, StoreError> {
        Ok(None)
    }
    async fn save_state(
        &self,
        _: &str,
        _: &str,
        _: u64,
        _: &serde_json::Value,
        _: &[triad_runtime::NewEvent],
    ) -> Result<u64, StoreError> {
        Err(StoreError::Conflict { expected: 0 })
    }
    async fn pending_outbox(&self, _: u32) -> Result<Vec<OutboxMessage>, StoreError> {
        Ok(Vec::new())
    }
    async fn mark_published(&self, _: &[i64]) -> Result<(), StoreError> {
        Ok(())
    }
    async fn lookup_idempotency(
        &self,
        _: &str,
        _: &str,
        _: &str,
    ) -> Result<Option<triad_runtime::CachedCommand>, StoreError> {
        Ok(None)
    }
    async fn append_idempotent(
        &self,
        _: &str,
        _: &str,
        expected: u64,
        _: &[triad_runtime::EventWrite],
        _: &triad_runtime::IdempotencyWrite,
    ) -> Result<triad_runtime::ApplyOutcome, StoreError> {
        Err(StoreError::Conflict { expected })
    }
}

#[tokio::test]
async fn a_conflict_re_renders_the_current_state() {
    let runtime = Arc::new(Runtime::new(&bank::app(), AlwaysConflict));
    let app = WebApp::new(runtime)
        .feature(Feature::new(account).example("new", Account::default()))
        .build();
    let (_, sse) = send(
        &app,
        form(
            "/accounts/a1/commands/Open",
            "owner=ada&overdraft_limit_cents=0&_triad_key=k",
        ),
    )
    .await;
    assert!(sse.contains("Someone changed this"), "{sse}");
    assert!(
        sse.contains("data-version=\"0\""),
        "the current state is rendered again: {sse}"
    );
    assert!(sse.contains("Account.Open"), "{sse}");
}

/// The command's own loads see a new account (so `Open` is accepted and the append conflicts).
/// The re-render after that sees an open account, which no longer has the Open form.
struct OpenThenConflict {
    loads: std::sync::atomic::AtomicU64,
}

impl OpenThenConflict {
    fn new() -> Self {
        Self {
            loads: std::sync::atomic::AtomicU64::new(0),
        }
    }
}

impl Store for OpenThenConflict {
    async fn load_events(&self, _: &str, _: &str) -> Result<Vec<StoredEvent>, StoreError> {
        let n = self.loads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        // Three conflict retries load before the handler re-renders.
        if n < 3 {
            return Ok(Vec::new());
        }
        Ok(vec![StoredEvent {
            version: 1,
            event_type: "Opened".into(),
            payload: serde_json::json!({
                "Opened": { "owner": "ada", "overdraft_limit_cents": 0 }
            }),
        }])
    }
    async fn append_events(
        &self,
        _: &str,
        _: &str,
        expected: u64,
        _: &[triad_runtime::NewEvent],
    ) -> Result<u64, StoreError> {
        Err(StoreError::Conflict { expected })
    }
    async fn load_state(
        &self,
        _: &str,
        _: &str,
    ) -> Result<Option<(u64, serde_json::Value)>, StoreError> {
        Ok(None)
    }
    async fn save_state(
        &self,
        _: &str,
        _: &str,
        _: u64,
        _: &serde_json::Value,
        _: &[triad_runtime::NewEvent],
    ) -> Result<u64, StoreError> {
        Err(StoreError::Conflict { expected: 0 })
    }
    async fn pending_outbox(&self, _: u32) -> Result<Vec<OutboxMessage>, StoreError> {
        Ok(Vec::new())
    }
    async fn mark_published(&self, _: &[i64]) -> Result<(), StoreError> {
        Ok(())
    }
    async fn lookup_idempotency(
        &self,
        _: &str,
        _: &str,
        _: &str,
    ) -> Result<Option<triad_runtime::CachedCommand>, StoreError> {
        Ok(None)
    }
    async fn append_idempotent(
        &self,
        _: &str,
        _: &str,
        expected: u64,
        _: &[triad_runtime::EventWrite],
        _: &triad_runtime::IdempotencyWrite,
    ) -> Result<triad_runtime::ApplyOutcome, StoreError> {
        Err(StoreError::Conflict { expected })
    }
}

#[tokio::test]
async fn a_conflict_keeps_the_message_when_the_form_is_gone() {
    let runtime = Arc::new(Runtime::new(&bank::app(), OpenThenConflict::new()));
    let app = WebApp::new(runtime).feature(Feature::new(account)).build();
    let (_, sse) = send(
        &app,
        form(
            "/accounts/a1/commands/Open",
            "owner=ada&overdraft_limit_cents=0&_triad_key=k",
        ),
    )
    .await;
    assert!(sse.contains("Someone changed this"), "{sse}");
    assert!(
        sse.contains("Account.Deposit"),
        "the saved open account is what is shown: {sse}"
    );
    assert!(
        !sse.contains("id=\"account-a1-open-error\""),
        "the open form is gone, so its error slot is not the target: {sse}"
    );
}

struct Capture(std::sync::Arc<std::sync::Mutex<Vec<String>>>);

impl tracing::Subscriber for Capture {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        event.record(&mut FieldVisit(self.0.as_ref()));
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

struct FieldVisit<'a>(&'a std::sync::Mutex<Vec<String>>);

impl tracing::field::Visit for FieldVisit<'_> {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        self.0
            .lock()
            .unwrap()
            .push(format!("{}={value:?}", field.name()));
    }
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        self.0
            .lock()
            .unwrap()
            .push(format!("{}={value}", field.name()));
    }
}

/// Idempotency lookup fails, so the command becomes an internal error before `decide`.
struct BrokenIdempotency;

impl Store for BrokenIdempotency {
    async fn load_events(&self, _: &str, _: &str) -> Result<Vec<StoredEvent>, StoreError> {
        Ok(Vec::new())
    }
    async fn append_events(
        &self,
        _: &str,
        _: &str,
        _: u64,
        _: &[triad_runtime::NewEvent],
    ) -> Result<u64, StoreError> {
        Ok(0)
    }
    async fn load_state(
        &self,
        _: &str,
        _: &str,
    ) -> Result<Option<(u64, serde_json::Value)>, StoreError> {
        Ok(None)
    }
    async fn save_state(
        &self,
        _: &str,
        _: &str,
        _: u64,
        _: &serde_json::Value,
        _: &[triad_runtime::NewEvent],
    ) -> Result<u64, StoreError> {
        Ok(1)
    }
    async fn pending_outbox(&self, _: u32) -> Result<Vec<OutboxMessage>, StoreError> {
        Ok(Vec::new())
    }
    async fn mark_published(&self, _: &[i64]) -> Result<(), StoreError> {
        Ok(())
    }
    async fn lookup_idempotency(
        &self,
        _: &str,
        _: &str,
        _: &str,
    ) -> Result<Option<triad_runtime::CachedCommand>, StoreError> {
        Err(StoreError::Backend("idempotency down".into()))
    }
}

#[tokio::test(flavor = "current_thread")]
async fn an_internal_error_logs_the_request_trace_id() {
    let lines = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let app = WebApp::new(Arc::new(Runtime::new(&bank::app(), BrokenIdempotency)))
        .feature(Feature::new(account))
        .build();
    let _guard = tracing::subscriber::set_default(Capture(std::sync::Arc::clone(&lines)));
    tracing::callsite::rebuild_interest_cache();
    let request = Request::post("/accounts/a1/commands/Open")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header("datastar-request", "true")
        .header("x-request-id", "req-1")
        .body(Body::from(
            "owner=ada&overdraft_limit_cents=0&_triad_key=k".to_owned(),
        ))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(
        response
            .headers()
            .get("x-request-id")
            .and_then(|v| v.to_str().ok()),
        Some("req-1")
    );
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let sse = String::from_utf8_lossy(&bytes);
    assert!(sse.contains("Something went wrong"), "{sse}");
    assert!(
        sse.contains("req-1"),
        "the debug note should quote the trace id: {sse}"
    );
    drop(_guard);
    let logged = lines.lock().unwrap().join("\n");
    assert!(
        logged.contains("req-1"),
        "the log line should include the request trace id:\n{logged}"
    );

    let noisy = "a".repeat(200);
    let capped = Request::post("/accounts/a1/commands/Open")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header("datastar-request", "true")
        .header("x-request-id", noisy)
        .body(Body::from(
            "owner=ada&overdraft_limit_cents=0&_triad_key=k2".to_owned(),
        ))
        .unwrap();
    let response = app.oneshot(capped).await.unwrap();
    let echoed = response
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert_eq!(echoed.len(), 128);
    assert!(echoed.chars().all(|c| c == 'a'), "{echoed}");
}

async fn next_text(body: &mut Body) -> String {
    let frame = tokio::time::timeout(Duration::from_secs(5), body.frame())
        .await
        .expect("an event within 5s")
        .expect("the stream is open")
        .expect("no body error");
    String::from_utf8_lossy(frame.data_ref().expect("a data frame")).into_owned()
}

#[tokio::test]
async fn live_streams_are_gzipped_and_each_event_decodes_on_arrival() {
    use std::io::Read as _;
    let app = web().build();
    let response = app
        .clone()
        .oneshot(
            Request::get("/accounts/a1/live")
                .header(header::ACCEPT_ENCODING, "gzip")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.headers()[header::CONTENT_ENCODING], "gzip");
    let mut body = response.into_body();
    let frame = tokio::time::timeout(Duration::from_secs(5), body.frame())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let compressed = frame.into_data().unwrap();
    // The stream is not finished, so read what the sync flush made available.
    let mut decoder = flate2::read::GzDecoder::new(&compressed[..]);
    let mut text = String::new();
    let _ = decoder.read_to_string(&mut text);
    assert!(
        text.starts_with("event: datastar-patch-elements\n"),
        "{text}"
    );
    assert!(text.contains("data-version=\"0\""), "{text}");
}

fn live_app() -> (Router, Arc<MemoryStore>, ProjectionRunner<Arc<MemoryStore>>) {
    let store = Arc::new(MemoryStore::new());
    let runtime = Arc::new(Runtime::new(&bank::app(), Arc::clone(&store)));
    let router = WebApp::new(runtime)
        .live_query(QueryRoute::new("Balance"))
        .build();
    let runner = ProjectionRunner::new(&bank::app(), Arc::clone(&store));
    (router, store, runner)
}

async fn sse(app: &Router, uri: &str) -> Body {
    let response = app
        .clone()
        .oneshot(Request::get(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "text/event-stream"
    );
    response.into_body()
}

#[tokio::test]
async fn two_clients_on_one_live_query_both_get_the_update() {
    let (app, store, runner) = live_app();
    let mut first = sse(&app, "/accounts/a1/balance/live").await;
    let mut second = sse(&app, "/accounts/a1/balance/live").await;
    let opening = next_text(&mut first).await;
    let other = next_text(&mut second).await;
    assert!(opening.contains("not found"), "{opening}");
    assert!(other.contains("not found"), "{other}");

    deposit(&store, 500).await;
    runner.catch_up().await.unwrap();
    let left = next_text(&mut first).await;
    let right = next_text(&mut second).await;
    assert!(left.contains("500"), "{left}");
    assert!(right.contains("500"), "{right}");
    assert!(runner.folded_to("AccountBalance").await.unwrap() > 0);
}

#[tokio::test]
async fn a_reconnecting_client_gets_the_current_answer() {
    let (app, store, runner) = live_app();
    deposit(&store, 500).await;
    runner.catch_up().await.unwrap();
    let mut body = sse(&app, "/accounts/a1/balance/live").await;
    let current = next_text(&mut body).await;
    assert!(
        current.contains("500"),
        "the first frame is the current answer, not an empty one: {current}"
    );
    // Datastar appends ?datastar={} to the GET. That must not change the element id.
    let mut with_datastar = sse(&app, "/accounts/a1/balance/live?datastar=%7B%7D").await;
    let patched = next_text(&mut with_datastar).await;
    assert!(patched.contains("id=\"query-balance-id-a1\""), "{patched}");
}

#[tokio::test]
async fn a_missed_wakeup_still_ends_current() {
    let (app, store, runner) = live_app();
    let mut body = sse(&app, "/accounts/a1/balance/live").await;
    let opening = next_text(&mut body).await;
    assert!(opening.contains("not found"), "{opening}");

    store.set_change_notifications(false);
    deposit(&store, 100).await;
    runner.catch_up().await.unwrap();
    deposit(&store, 50).await;
    runner.catch_up().await.unwrap();
    let early = tokio::time::timeout(Duration::from_millis(200), body.frame()).await;
    assert!(
        early.is_err(),
        "the two commits were silent; the page must not stick on the first one"
    );

    store.set_change_notifications(true);
    store.wake();
    let current = next_text(&mut body).await;
    assert!(
        current.contains("150"),
        "one later wake re-runs the query and ends current: {current}"
    );
    assert!(
        !current.contains("\"balance_cents\":100"),
        "the missed middle answer is not what the page shows: {current}"
    );
}

#[tokio::test]
async fn a_live_query_is_not_mounted_until_the_app_registers_it() {
    let runtime = Arc::new(Runtime::new(&bank::app(), MemoryStore::new()));
    let app = WebApp::new(runtime).build();
    let response = app
        .oneshot(
            Request::get("/accounts/a1/balance/live")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_denying_authorize_refuses_the_live_query() {
    let runtime = Arc::new(Runtime::new(&bank::app(), MemoryStore::new()));
    let app = WebApp::new(runtime)
        .live_query(
            QueryRoute::new("Balance")
                .authorize(|_| Err(Problem::new(StatusCode::FORBIDDEN, "triad.forbidden", "no"))),
        )
        .build();
    let response = app
        .oneshot(
            Request::get("/accounts/a1/balance/live")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn an_undeclared_live_query_parameter_is_rejected() {
    let (app, _store, _runner) = live_app();
    let response = app
        .oneshot(
            Request::get("/accounts/a1/balance/live?extra=1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

async fn deposit(store: &Arc<MemoryStore>, cents: u64) {
    let runtime = Runtime::new(&bank::app(), Arc::clone(store));
    let id = "a1".to_owned();
    let version = runtime.load::<Account>(&id).await.unwrap().version;
    if version == 0 {
        runtime
            .execute::<Account>(
                &id,
                &AccountCommand::Open {
                    owner: "ada".into(),
                    overdraft_limit_cents: 0,
                },
                &Ctx::default(),
            )
            .await
            .unwrap();
    }
    runtime
        .execute::<Account>(
            &id,
            &AccountCommand::Deposit {
                amount_cents: NonZeroU64::new(cents).expect("cents"),
            },
            &Ctx::default(),
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn a_binary_asset_is_cached_and_never_gzipped() {
    static FONT: &[u8] = b"wOF2 not really a font";
    let app = web()
        .asset("/assets/fonts/paw-1.woff2", FONT, "font/woff2")
        .build();
    let response = app
        .clone()
        .oneshot(
            Request::get("/assets/fonts/paw-1.woff2")
                .header(header::ACCEPT_ENCODING, "gzip")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "font/woff2");
    assert!(!response.headers().contains_key(header::CONTENT_ENCODING));
    assert!(
        response.headers()[header::CACHE_CONTROL]
            .to_str()
            .unwrap()
            .contains("immutable")
    );
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(&bytes[..], FONT);
}

#[tokio::test]
async fn pages_are_gzipped_for_browsers_that_accept_it() {
    let app = web().build();
    let response = app
        .clone()
        .oneshot(
            Request::get("/accounts/acc-1")
                .header(header::ACCEPT_ENCODING, "gzip")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_ENCODING], "gzip");
}

mod gallery {
    use serde::{Deserialize, Serialize};
    use triad_web::gallery::{Component, Gallery};

    use super::*;

    #[derive(Clone, Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
    struct BadgeProps {
        label: String,
        warn: bool,
    }

    fn badge(props: &BadgeProps) -> Markup {
        html! { span.badge.warn[props.warn] { (props.label) } }
    }

    fn gallery() -> Gallery {
        Gallery::new().component(
            Component::new("badge", badge)
                .example(
                    "ok",
                    BadgeProps {
                        label: "In stock".into(),
                        warn: false,
                    },
                )
                .example(
                    "warn",
                    BadgeProps {
                        label: "Low".into(),
                        warn: true,
                    },
                ),
        )
    }

    #[tokio::test]
    async fn debug_builds_serve_the_gallery_with_its_own_framing_policy() {
        let app = web().gallery(gallery()).build();
        let (status, index) = send(
            &app,
            Request::get("/_triad/components")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        if cfg!(debug_assertions) {
            assert_eq!(status, StatusCode::OK);
            assert!(index.contains("badge"));
            let response = app
                .clone()
                .oneshot(
                    Request::get("/_triad/components/badge/frame?example=warn&p.label=Out")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            let csp = response.headers()[header::CONTENT_SECURITY_POLICY]
                .to_str()
                .unwrap()
                .to_owned();
            assert!(csp.contains("frame-ancestors 'self'"), "{csp}");
            let bytes = response.into_body().collect().await.unwrap().to_bytes();
            let html = String::from_utf8_lossy(&bytes);
            assert!(html.contains(r#"class="badge warn""#), "{html}");
            assert!(html.contains(">Out<"), "the props override wins: {html}");
        } else {
            assert_eq!(status, StatusCode::NOT_FOUND);
        }
    }
}

fn web_with_badge() -> WebApp<MemoryStore> {
    let runtime = Arc::new(Runtime::new(&bank::app(), MemoryStore::new()));
    WebApp::new(runtime).feature(
        Feature::new(account).view("badge", |view: View<'_, Account>| {
            html! { span.badge { (view.state.balance_cents) } }
        }),
    )
}

#[tokio::test]
async fn a_form_can_ask_for_a_named_view_back() {
    let app = web_with_badge().build();
    let (_, sse) = send(
        &app,
        form(
            "/accounts/a1/commands/Open",
            "owner=ada&overdraft_limit_cents=0&_triad_key=k1&_triad_view=badge",
        ),
    )
    .await;
    assert!(sse.contains("id=\"account-a1--badge\""), "{sse}");
    assert!(sse.contains("class=\"badge\""), "{sse}");
    // The form is not inside the badge, so it gets a fresh key in a second patch.
    assert!(sse.contains("id=\"account-a1-open-key\""), "{sse}");
}

#[tokio::test]
async fn a_named_view_is_live_and_an_unknown_one_is_not_found() {
    let app = web_with_badge().build();
    let response = app
        .clone()
        .oneshot(
            Request::get("/accounts/a1/live?view=badge")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let mut body = response.into_body();
    let first = next_text(&mut body).await;
    assert!(first.contains("account-a1--badge"), "{first}");

    // The main view and the badge are watched together: one change updates both.
    let main = app
        .clone()
        .oneshot(
            Request::get("/accounts/a1/live")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let mut main = main.into_body();
    next_text(&mut main).await;
    send(
        &app,
        form(
            "/accounts/a1/commands/Open",
            "owner=ada&overdraft_limit_cents=0",
        ),
    )
    .await;
    assert!(next_text(&mut body).await.contains("data-version=\"1\""));
    assert!(next_text(&mut main).await.contains("data-version=\"1\""));

    let (status, _) = send(
        &app,
        Request::get("/accounts/a1/live?view=nope")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[test]
fn named_views_are_checked_against_the_catalog() {
    assert_eq!(web_with_badge().check_forms(), []);
}

#[tokio::test]
async fn an_instance_gets_its_own_form_id_and_error_slot() {
    let form = CommandForm::new::<Account>(&"a1".to_owned(), "Deposit").instance("line 2");
    let html = form.render(html! { button { "Go" } }).into_string();
    assert!(
        html.contains("id=\"account-a1-deposit--line.202\""),
        "{html}"
    );
    assert!(
        html.contains("name=\"_triad_form\" value=\"line 2\""),
        "{html}"
    );

    // A rejection lands in that instance's error slot.
    let app = web().build();
    let (_, sse) = send(
        &app,
        form_req(
            "/accounts/a1/commands/Deposit",
            "amount_cents=5&_triad_form=line%202",
        ),
    )
    .await;
    assert!(sse.contains("account-a1-deposit--line.202-error"), "{sse}");
}

fn form_req(uri: &str, body: &str) -> Request<Body> {
    form(uri, body)
}

/// The dev dashboard reads the mounted features to say how commands reach each aggregate.
#[cfg(debug_assertions)]
#[tokio::test]
async fn debug_builds_list_the_mounted_features_for_the_dashboard() {
    let response = web()
        .build()
        .oneshot(
            Request::get("/_triad/web/features")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let features: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        features,
        serde_json::json!([{
            "aggregate": "Account",
            "base": "/accounts",
            "commands": "/accounts/{id}/commands/{variant}",
        }])
    );
}
