//! Live views: one task per app follows the global log and re-renders each changed view once,
//! however many browsers are watching it. A page holds one SSE connection for all of its live
//! views ([`crate::mux`]); each view also has its own `/live` route.

use std::collections::HashMap;
use std::convert::Infallible;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use tokio::sync::watch;
use triad_http::Shared;
use triad_runtime::Store;

use crate::Shutdown;
use crate::sse::KEEP_ALIVE;

/// How long an idle live connection waits before sending a keep-alive comment.
pub(crate) const KEEP_ALIVE_EVERY: Duration = Duration::from_secs(15);

/// How often the hub reads the log when the store cannot notify (`Store::changes` is `None`).
const POLL_EVERY: Duration = Duration::from_secs(1);

/// Events read per `read_all` call while catching up.
const BATCH: u32 = 500;

pub(crate) type Render =
    Arc<dyn Fn() -> Pin<Box<dyn Future<Output = Option<String>> + Send>> + Send + Sync>;

type Key = (&'static str, String);

/// One watched view: aggregate, stream id and view name (`""` for the main view).
type ViewKey = (&'static str, String, &'static str);

/// One watched view: the latest rendered SSE event and how to render it again.
pub(crate) struct Watched {
    latest: watch::Sender<Arc<str>>,
    render: Render,
}

impl Watched {
    pub(crate) fn subscribe(&self) -> watch::Receiver<Arc<str>> {
        self.latest.subscribe()
    }

    /// Renders the view and sends it to every connection. `false` when rendering failed.
    pub(crate) async fn refresh(&self) -> bool {
        match (self.render)().await {
            Some(event) => {
                self.latest.send_replace(Arc::from(event));
                true
            }
            None => false,
        }
    }

    /// Like [`refresh`](Self::refresh), but skips a render that matches what subscribers
    /// already have. A wake-up is not a new answer.
    pub(crate) async fn refresh_if_changed(&self) -> bool {
        match (self.render)().await {
            Some(event) => {
                let same = self.latest.borrow().as_ref() == event.as_str();
                if !same {
                    self.latest.send_replace(Arc::from(event));
                }
                true
            }
            None => false,
        }
    }
}

/// Follows the store's global log for every live view in one [`WebApp`](crate::WebApp).
pub(crate) struct Hub<S> {
    runtime: Shared<S>,
    watched: Mutex<HashMap<ViewKey, Weak<Watched>>>,
    started: tokio::sync::OnceCell<bool>,
    shutdown: Shutdown,
}

impl<S: Store + 'static> Hub<S> {
    pub(crate) fn new(runtime: Shared<S>, shutdown: Shutdown) -> Arc<Self> {
        Arc::new(Self {
            runtime,
            watched: Mutex::new(HashMap::new()),
            started: tokio::sync::OnceCell::new(),
            shutdown,
        })
    }

    /// Starts following the log (once). Await this before rendering a view for the first
    /// time, so no change between that render and the follower's first read is missed.
    pub(crate) async fn start(self: &Arc<Self>) {
        let hub = Arc::clone(self);
        let shutdown = self.shutdown.subscribe();
        self.started
            .get_or_init(|| async move {
                match hub.runtime.store().log_head().await {
                    Ok(head) => {
                        let changes = hub.runtime.store().changes();
                        tokio::spawn(follow(Arc::downgrade(&hub), head, changes, shutdown));
                        true
                    }
                    Err(error) => {
                        tracing::warn!(%error, "live views are off: this store has no global log");
                        false
                    }
                }
            })
            .await;
    }

    /// The shared entry for one view, created on first use (then rendered by the caller with
    /// [`refresh`](Watched::refresh)). Keep the `Arc` for as long as the connection is open;
    /// the hub forgets views nobody holds.
    pub(crate) fn watch(
        &self,
        aggregate: &'static str,
        id: String,
        view: &'static str,
        render: Render,
    ) -> (Arc<Watched>, bool) {
        let mut watched = self
            .watched
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let key = (aggregate, id, view);
        if let Some(existing) = watched.get(&key).and_then(Weak::upgrade) {
            return (existing, false);
        }
        let entry = Arc::new(Watched {
            latest: watch::Sender::new(Arc::from("")),
            render,
        });
        watched.insert(key, Arc::downgrade(&entry));
        (entry, true)
    }

    /// Every open view of one aggregate instance (its main view and any named views).
    fn live(&self, key: &Key) -> Vec<Arc<Watched>> {
        let mut watched = self
            .watched
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        watched.retain(|_, entry| entry.strong_count() > 0);
        watched
            .iter()
            .filter(|((aggregate, id, _), _)| *aggregate == key.0 && *id == key.1)
            .filter_map(|(_, entry)| entry.upgrade())
            .collect()
    }
}

/// The hub's loop: wait for a change, read the new log records, re-render each changed view.
/// Exits when the app (and so the hub) is dropped.
async fn follow<S: Store + 'static>(
    hub: Weak<Hub<S>>,
    mut cursor: u64,
    mut changes: Option<watch::Receiver<u64>>,
    mut shutdown: watch::Receiver<bool>,
) {
    let mut warned = false;
    loop {
        if *shutdown.borrow() {
            return;
        }
        // A hole that closes by rollback sends no NOTIFY. While one is open, look again
        // quickly instead of sleeping out the 30 second listen timeout. The store also wakes
        // `changes` when the hole can move; this bound covers a missed wake.
        let waiting = hub
            .upgrade()
            .is_some_and(|hub| hub.runtime.store().waiting_position().is_some());
        let budget = if waiting {
            Duration::from_millis(200)
        } else {
            Duration::from_secs(30)
        };
        let closed = tokio::select! {
            biased;
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow_and_update() {
                    return;
                }
                false
            }
            closed = wait_for_log(&mut changes, waiting, budget) => closed,
        };
        if closed {
            changes = None;
        }
        let Some(hub) = hub.upgrade() else { return };
        let mut changed: Vec<Key> = Vec::new();
        loop {
            match hub.runtime.store().read_all(cursor, BATCH).await {
                Ok(records) => {
                    warned = false;
                    let Some(last) = records.last() else { break };
                    cursor = last.position;
                    let full = records.len() >= BATCH as usize;
                    for record in records {
                        let Some(model) = hub.runtime.catalog().aggregate(&record.aggregate) else {
                            continue;
                        };
                        let key = (static_name(&model.name), record.stream_id);
                        if !changed.contains(&key) {
                            changed.push(key);
                        }
                    }
                    if !full {
                        break;
                    }
                }
                Err(error) => {
                    if !warned {
                        tracing::warn!(%error, "live views could not read the log; retrying");
                        warned = true;
                    }
                    break;
                }
            }
        }
        for key in changed {
            for entry in hub.live(&key) {
                if let Some(event) = (entry.render)().await {
                    entry.latest.send_replace(Arc::from(event));
                }
            }
        }
    }
}

/// Aggregate names live for the whole program (they come from `Aggregate::NAME`); the catalog
/// stores them as `String`. This interns each name once.
fn static_name(name: &str) -> &'static str {
    static NAMES: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut names = NAMES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(found) = names.iter().find(|n| **n == name) {
        return found;
    }
    let leaked: &'static str = Box::leak(name.to_owned().into_boxed_str());
    names.push(leaked);
    leaked
}

/// Waits for a log wake-up. `true` when the store's watch channel closed.
async fn wait_for_log(
    changes: &mut Option<watch::Receiver<u64>>,
    waiting: bool,
    budget: Duration,
) -> bool {
    match changes.as_mut() {
        Some(rx) => {
            let woke = tokio::time::timeout(budget, rx.changed()).await;
            matches!(woke, Ok(Err(_)))
        }
        None => {
            tokio::time::sleep(if waiting { budget } else { POLL_EVERY }).await;
            false
        }
    }
}

/// The SSE response for one live view: the current render, then every change, with
/// keep-alives. Compressed with gzip (flushed after every event) when the browser accepts it.
/// The stream ends when `shutdown` fires, so a browser tab cannot hold the process open.
pub(crate) fn stream(
    entry: Arc<Watched>,
    request: &HeaderMap,
    shutdown: watch::Receiver<bool>,
) -> Response {
    let mut rx = entry.subscribe();
    rx.mark_changed();
    // The stream holds `entry`, so the hub keeps rendering this view while it is open.
    let events = futures_util::stream::unfold((entry, rx), |(entry, mut rx)| async move {
        loop {
            rx.changed().await.ok()?;
            let latest = rx.borrow_and_update().clone();
            if !latest.is_empty() {
                return Some((Bytes::from(latest.as_bytes().to_vec()), (entry, rx)));
            }
        }
    });
    respond(Box::pin(events), request, shutdown)
}

/// Event text for one SSE response, each item one or more whole events.
pub(crate) type Events = Pin<Box<dyn futures_util::Stream<Item = Bytes> + Send>>;

/// Sends `events` as `text/event-stream`: a keep-alive comment after [`KEEP_ALIVE_EVERY`] of
/// quiet, gzip (one compressor for the whole stream, flushed after every event) when the
/// browser accepts it, and the end of the response when `shutdown` fires or `events` ends.
pub(crate) fn respond(
    events: Events,
    request: &HeaderMap,
    shutdown: watch::Receiver<bool>,
) -> Response {
    let gzip = crate::assets::accepts_gzip(request);
    let state = Conn {
        events,
        shutdown,
        encoder: gzip
            .then(|| flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast())),
        closed: false,
    };
    let body = futures_util::stream::unfold(state, |mut conn| async move {
        use futures_util::StreamExt as _;
        if conn.closed {
            return None;
        }
        if *conn.shutdown.borrow() {
            return conn.end();
        }
        let text: Bytes = loop {
            tokio::select! {
                biased;
                changed = conn.shutdown.changed() => {
                    if changed.is_err() || *conn.shutdown.borrow_and_update() {
                        return conn.end();
                    }
                }
                next = conn.events.next() => match next {
                    Some(text) => break text,
                    None => return conn.end(),
                },
                () = tokio::time::sleep(KEEP_ALIVE_EVERY) => {
                    break Bytes::from_static(KEEP_ALIVE.as_bytes());
                }
            }
        };
        let bytes = conn.encode(&text);
        Some((Ok::<_, Infallible>(bytes), conn))
    });
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    headers.insert("x-accel-buffering", HeaderValue::from_static("no"));
    headers.insert(header::VARY, HeaderValue::from_static("accept-encoding"));
    if gzip {
        headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
    }
    (StatusCode::OK, headers, Body::from_stream(body)).into_response()
}

struct Conn {
    events: Events,
    shutdown: watch::Receiver<bool>,
    encoder: Option<flate2::write::GzEncoder<Vec<u8>>>,
    /// Set once the stream has produced its last frame (the gzip trailer, if any).
    closed: bool,
}

impl Conn {
    fn encode(&mut self, text: &[u8]) -> Bytes {
        use std::io::Write as _;
        let Some(encoder) = self.encoder.as_mut() else {
            return Bytes::copy_from_slice(text);
        };
        // Writing to and flushing a Vec cannot fail. The sync flush makes the event decodable
        // by the browser now, while later events still share the compression window.
        let _ = encoder.write_all(text);
        let _ = encoder.flush();
        Bytes::from(std::mem::take(encoder.get_mut()))
    }

    /// One last frame, then the stream ends. Gzip connections get the trailer `finish` writes;
    /// dropping the encoder without it leaves the browser with a truncated stream.
    fn end(mut self) -> Option<(Result<Bytes, Infallible>, Conn)> {
        if self.closed {
            return None;
        }
        self.closed = true;
        let encoder = self.encoder.take()?;
        let bytes = encoder.finish().unwrap_or_default();
        if bytes.is_empty() {
            return None;
        }
        Some((Ok(Bytes::from(bytes)), self))
    }
}

/// How many live-query subscriptions one process keeps. Further connections get 503.
pub(crate) const MAX_LIVE_QUERIES: usize = 256;

/// How many query re-runs happen at once after a wake.
const REFRESH_AT_ONCE: usize = 8;

/// What the follower needs to decide whether one subscription is stale.
pub(crate) struct WatchQuery {
    /// `name` plus the canonical JSON of the parameters after scope. Not the DOM id.
    pub key: String,
    /// Projection the query reads.
    pub projection: String,
    /// `true` when the projection folds the log on each query.
    pub on_request: bool,
    /// Aggregate names an on-request projection reads (`Account` from `Account.Deposited`).
    pub reads: Vec<String>,
}

struct Slot {
    watched: Weak<Watched>,
    projection: String,
    on_request: bool,
    reads: Vec<String>,
    /// Checkpoint last rendered. Background queries skip a wake that did not move it.
    seen: Arc<std::sync::Mutex<u64>>,
}

/// One task re-runs the live queries a wake can affect.
///
/// The wake ([`Store::changes`](triad_runtime::Store::changes)) carries no row. A subscriber
/// is told only when the rendered answer changed. A missed wake, or two wakes coalesced into
/// one, still ends on the current answer: the next run reads the rows as they are.
///
/// The task exits when [`Shutdown`] fires, the same signal that ends each SSE response.
pub(crate) struct QueryHub<S> {
    runtime: Shared<S>,
    watched: Mutex<HashMap<String, Slot>>,
    started: tokio::sync::OnceCell<()>,
    shutdown: Shutdown,
}

impl<S: Store + 'static> QueryHub<S> {
    pub(crate) fn new(runtime: Shared<S>, shutdown: Shutdown) -> Arc<Self> {
        Arc::new(Self {
            runtime,
            watched: Mutex::new(HashMap::new()),
            started: tokio::sync::OnceCell::new(),
            shutdown,
        })
    }

    pub(crate) fn subscribe(&self) -> watch::Receiver<bool> {
        self.shutdown.subscribe()
    }

    /// Subscribes to the store before returning, so a commit during the first render is not lost.
    pub(crate) async fn start(self: &Arc<Self>) {
        let hub = Arc::clone(self);
        let shutdown = self.shutdown.subscribe();
        self.started
            .get_or_init(|| async move {
                let cursor = hub.runtime.store().log_head().await.unwrap_or(0);
                let changes = hub.runtime.store().changes();
                tokio::spawn(follow_queries(
                    Arc::downgrade(&hub),
                    cursor,
                    changes,
                    shutdown,
                ));
            })
            .await;
    }

    /// `Err` when this process is already watching [`MAX_LIVE_QUERIES`] distinct answers.
    pub(crate) fn watch(
        &self,
        spec: WatchQuery,
        render: Render,
    ) -> Result<(Arc<Watched>, bool), ()> {
        let mut watched = self
            .watched
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        watched.retain(|_, slot| slot.watched.strong_count() > 0);
        if let Some(existing) = watched
            .get(&spec.key)
            .and_then(|slot| slot.watched.upgrade())
        {
            return Ok((existing, false));
        }
        if watched.len() >= MAX_LIVE_QUERIES {
            return Err(());
        }
        let entry = Arc::new(Watched {
            latest: watch::Sender::new(Arc::from("")),
            render,
        });
        watched.insert(
            spec.key,
            Slot {
                watched: Arc::downgrade(&entry),
                projection: spec.projection,
                on_request: spec.on_request,
                reads: spec.reads,
                seen: Arc::new(std::sync::Mutex::new(0)),
            },
        );
        Ok((entry, true))
    }

    fn due(&self) -> Vec<Due> {
        let mut watched = self
            .watched
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        watched.retain(|_, slot| slot.watched.strong_count() > 0);
        watched
            .values()
            .filter_map(|slot| {
                slot.watched.upgrade().map(|watched| Due {
                    watched,
                    projection: slot.projection.clone(),
                    on_request: slot.on_request,
                    reads: slot.reads.clone(),
                    seen: Arc::clone(&slot.seen),
                })
            })
            .collect()
    }
}

struct Due {
    watched: Arc<Watched>,
    projection: String,
    on_request: bool,
    reads: Vec<String>,
    seen: Arc<std::sync::Mutex<u64>>,
}

async fn follow_queries<S: Store + 'static>(
    hub: Weak<QueryHub<S>>,
    mut cursor: u64,
    mut changes: Option<watch::Receiver<u64>>,
    mut shutdown: watch::Receiver<bool>,
) {
    let limit = Arc::new(tokio::sync::Semaphore::new(REFRESH_AT_ONCE));
    loop {
        if *shutdown.borrow() {
            return;
        }
        let waiting = hub
            .upgrade()
            .is_some_and(|hub| hub.runtime.store().waiting_position().is_some());
        let budget = if waiting {
            Duration::from_millis(200)
        } else {
            Duration::from_secs(30)
        };
        let closed = tokio::select! {
            biased;
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow_and_update() {
                    return;
                }
                false
            }
            closed = async {
                match changes.as_mut() {
                    Some(rx) => {
                        let woke = tokio::time::timeout(budget, rx.changed()).await;
                        matches!(woke, Ok(Err(_)))
                    }
                    None => {
                        tokio::time::sleep(if waiting { budget } else { POLL_EVERY }).await;
                        false
                    }
                }
            } => closed,
        };
        if closed {
            changes = None;
        }
        let Some(hub) = hub.upgrade() else { return };
        let mut changed = Vec::new();
        loop {
            match hub.runtime.store().read_all(cursor, BATCH).await {
                Ok(records) => {
                    let Some(last) = records.last() else { break };
                    cursor = last.position;
                    let full = records.len() >= BATCH as usize;
                    for record in records {
                        if !changed.contains(&record.aggregate) {
                            changed.push(record.aggregate);
                        }
                    }
                    if !full {
                        break;
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "live queries could not read the log; retrying");
                    break;
                }
            }
        }
        let due = hub.due();
        let mut selected = Vec::new();
        for slot in due {
            if slot.on_request {
                if slot.reads.iter().any(|name| changed.contains(name)) {
                    selected.push(slot.watched);
                }
                continue;
            }
            let position = projection_checkpoint(&hub, &slot.projection).await;
            let seen = *slot
                .seen
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            if position != seen {
                selected.push(slot.watched);
                *slot
                    .seen
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner()) = position;
            }
        }
        drop(hub);
        let mut tasks = Vec::new();
        for watched in selected {
            let limit = Arc::clone(&limit);
            tasks.push(tokio::spawn(async move {
                let Ok(_permit) = limit.acquire().await else {
                    return;
                };
                watched.refresh_if_changed().await;
            }));
        }
        for task in tasks {
            let _ = task.await;
        }
    }
}

async fn projection_checkpoint<S: Store>(_hub: &QueryHub<S>, name: &str) -> u64 {
    let metas = match _hub.runtime.store().projection_metas(name).await {
        Ok(metas) => metas,
        Err(_) => return 0,
    };
    metas
        .into_iter()
        .find(|meta| meta.active)
        .map(|meta| meta.position)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};

    #[test]
    fn finishing_the_encoder_after_a_flush_still_decodes() {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder
            .write_all(b"event: datastar-patch-elements\n\n")
            .unwrap();
        encoder.flush().unwrap();
        let mut bytes = std::mem::take(encoder.get_mut());
        bytes.extend(encoder.finish().unwrap_or_default());
        let mut text = String::new();
        flate2::read::GzDecoder::new(&bytes[..])
            .read_to_string(&mut text)
            .expect("a gzip stream without its trailer does not decode");
        assert!(text.contains("datastar-patch-elements"), "{text}");
    }
}
