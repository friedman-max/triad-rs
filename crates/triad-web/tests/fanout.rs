//! One fan-out per stream per process: however many browsers watch a view, a change costs one
//! read of the log and one load of the aggregate, not one per browser.

use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, header};
use bank::{Account, AccountCommand};
use http_body_util::BodyExt as _;
use tower::ServiceExt as _;
use triad_core::Ctx;
use triad_runtime::{
    EnrichedEvent, EventWrite, LogRecord, MemoryStore, NewEvent, OutboxMessage, Runtime, Store,
    StoreError, StoredEvent,
};
use triad_web::prelude::*;

/// The store the web app reads through. It counts the reads that a live view costs: log
/// reads (`read_all`) and aggregate loads. Commands go to the same `MemoryStore` around it.
struct Counting {
    inner: Arc<MemoryStore>,
    log_reads: AtomicU64,
    loads: AtomicU64,
}

impl Counting {
    fn reads(&self) -> (u64, u64) {
        (
            self.log_reads.load(Ordering::SeqCst),
            self.loads.load(Ordering::SeqCst),
        )
    }
}

impl Store for Counting {
    fn changes(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        self.inner.changes()
    }
    async fn read_all(&self, after: u64, limit: u32) -> Result<Vec<LogRecord>, StoreError> {
        self.log_reads.fetch_add(1, Ordering::SeqCst);
        self.inner.read_all(after, limit).await
    }
    async fn log_head(&self) -> Result<u64, StoreError> {
        self.inner.log_head().await
    }
    async fn load_events(&self, aggregate: &str, id: &str) -> Result<Vec<StoredEvent>, StoreError> {
        self.loads.fetch_add(1, Ordering::SeqCst);
        self.inner.load_events(aggregate, id).await
    }
    async fn load_enriched(
        &self,
        aggregate: &str,
        id: &str,
    ) -> Result<Vec<EnrichedEvent>, StoreError> {
        self.loads.fetch_add(1, Ordering::SeqCst);
        self.inner.load_enriched(aggregate, id).await
    }
    async fn load_enriched_after(
        &self,
        aggregate: &str,
        id: &str,
        after_version: u64,
    ) -> Result<Vec<EnrichedEvent>, StoreError> {
        self.loads.fetch_add(1, Ordering::SeqCst);
        self.inner
            .load_enriched_after(aggregate, id, after_version)
            .await
    }
    async fn load_state(
        &self,
        aggregate: &str,
        id: &str,
    ) -> Result<Option<(u64, serde_json::Value)>, StoreError> {
        self.loads.fetch_add(1, Ordering::SeqCst);
        self.inner.load_state(aggregate, id).await
    }
    async fn append_events(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        events: &[NewEvent],
    ) -> Result<u64, StoreError> {
        self.inner
            .append_events(aggregate, id, expected_version, events)
            .await
    }
    async fn append_writes(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        events: &[EventWrite],
    ) -> Result<u64, StoreError> {
        self.inner
            .append_writes(aggregate, id, expected_version, events)
            .await
    }
    async fn save_state(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        state: &serde_json::Value,
        events: &[NewEvent],
    ) -> Result<u64, StoreError> {
        self.inner
            .save_state(aggregate, id, expected_version, state, events)
            .await
    }
    async fn pending_outbox(&self, limit: u32) -> Result<Vec<OutboxMessage>, StoreError> {
        self.inner.pending_outbox(limit).await
    }
    async fn mark_published(&self, ids: &[i64]) -> Result<(), StoreError> {
        self.inner.mark_published(ids).await
    }
}

fn balance(view: View<'_, Account>) -> Markup {
    html! { p.balance { (view.state.balance_cents) } }
}

/// The web app over a counting store, and a runtime for commands over the same memory store.
fn app() -> (Router, Arc<Counting>, Runtime<Arc<MemoryStore>>) {
    let memory = Arc::new(MemoryStore::new());
    let counting = Arc::new(Counting {
        inner: Arc::clone(&memory),
        log_reads: AtomicU64::new(0),
        loads: AtomicU64::new(0),
    });
    let web = WebApp::new(Arc::new(Runtime::new(&bank::app(), Arc::clone(&counting))))
        .feature(Feature::new(balance));
    let commands = Runtime::new(&bank::app(), memory);
    (web.build(), counting, commands)
}

async fn open(app: &Router, uri: &str, gzip: bool) -> Body {
    let mut request = Request::get(uri);
    if gzip {
        request = request.header(header::ACCEPT_ENCODING, "gzip");
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "text/event-stream"
    );
    response.into_body()
}

/// Reads frames until `needle` arrives. Returns what arrived.
async fn until(body: &mut Body, needle: &str) -> String {
    let mut seen = String::new();
    while !seen.contains(needle) {
        let frame = tokio::time::timeout(Duration::from_secs(5), body.frame())
            .await
            .unwrap_or_else(|_| panic!("`{needle}` within 5s; got {seen}"))
            .expect("the stream is open")
            .expect("no body error");
        if let Some(data) = frame.data_ref() {
            seen.push_str(&String::from_utf8_lossy(data));
        }
    }
    seen
}

async fn open_account(commands: &Runtime<Arc<MemoryStore>>) {
    let open = AccountCommand::Open {
        owner: "ada".into(),
        overdraft_limit_cents: 0,
    };
    commands
        .execute::<Account>(&"a1".to_owned(), &open, &Ctx::default())
        .await
        .unwrap();
}

async fn deposit(commands: &Runtime<Arc<MemoryStore>>, cents: u64) {
    let deposit = AccountCommand::Deposit {
        amount_cents: NonZeroU64::new(cents).expect("cents"),
    };
    commands
        .execute::<Account>(&"a1".to_owned(), &deposit, &Ctx::default())
        .await
        .unwrap();
}

#[tokio::test]
async fn twelve_browsers_on_one_view_cost_one_log_read_and_one_load_per_change() {
    // Given an open account, ten browsers on its view's own route and two on page streams
    let (app, store, commands) = app();
    open_account(&commands).await;
    let mut browsers = Vec::new();
    for _ in 0..10 {
        browsers.push(open(&app, "/accounts/a1/live", false).await);
    }
    for _ in 0..2 {
        browsers.push(open(&app, "/_triad/web/live?s=%2Faccounts%2Fa1%2Flive", false).await);
    }
    for body in &mut browsers {
        until(body, "data-version=\"1\"").await;
    }
    let opened = store.reads();
    assert_eq!(
        opened.1, 1,
        "the view was rendered once for twelve browsers"
    );

    // When one deposit lands
    deposit(&commands, 500).await;

    // Then every browser gets it, and the process read the log once and loaded the account once
    for body in &mut browsers {
        let update = until(body, "data-version=\"2\"").await;
        assert!(update.contains("<p class=\"balance\">500</p>"), "{update}");
    }
    let (log_reads, loads) = store.reads();
    assert_eq!(loads - opened.1, 1, "one load for twelve browsers");
    assert_eq!(log_reads - opened.0, 1, "one log read, not one per browser");

    // And a second change costs the same again
    let before = store.reads();
    deposit(&commands, 25).await;
    for body in &mut browsers {
        until(body, "data-version=\"3\"").await;
    }
    let after = store.reads();
    assert_eq!(after.1 - before.1, 1, "one load per change");
    assert_eq!(after.0 - before.0, 1, "one log read per change");
}

#[tokio::test]
async fn a_gzipped_stream_delivers_each_change_as_it_happens() {
    use std::io::Read as _;
    // Given a gzipped live stream that has sent the current view
    let (app, _store, commands) = app();
    open_account(&commands).await;
    let mut body = open(&app, "/accounts/a1/live", true).await;
    let mut compressed = Vec::new();
    let decoded = |frame: &[u8], compressed: &mut Vec<u8>| {
        compressed.extend_from_slice(frame);
        let mut text = String::new();
        // The stream is still open, so this reads what each sync flush made decodable.
        let _ = flate2::read::GzDecoder::new(&compressed[..]).read_to_string(&mut text);
        text
    };
    let first = tokio::time::timeout(Duration::from_secs(5), body.frame())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let text = decoded(first.data_ref().unwrap(), &mut compressed);
    assert!(text.contains("data-version=\"1\""), "{text}");

    // When a change lands
    deposit(&commands, 700).await;

    // Then the next frame alone makes the change readable, without the stream ending
    let next = tokio::time::timeout(Duration::from_secs(5), body.frame())
        .await
        .expect("the change arrives while the stream is open")
        .unwrap()
        .unwrap();
    let text = decoded(next.data_ref().unwrap(), &mut compressed);
    assert!(text.contains("<p class=\"balance\">700</p>"), "{text}");
}
