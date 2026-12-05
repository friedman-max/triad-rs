//! Live views: one task per app follows the global log and re-renders each changed view once,
//! however many browsers are watching it. Each browser holds one SSE connection per view.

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
}

/// Follows the store's global log for every live view in one [`WebApp`](crate::WebApp).
pub(crate) struct Hub<S> {
    runtime: Shared<S>,
    watched: Mutex<HashMap<Key, Weak<Watched>>>,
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
        render: Render,
    ) -> (Arc<Watched>, bool) {
        let mut watched = self
            .watched
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let key = (aggregate, id);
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

    fn live(&self, key: &Key) -> Option<Arc<Watched>> {
        let mut watched = self
            .watched
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        watched.retain(|_, entry| entry.strong_count() > 0);
        watched.get(key).and_then(Weak::upgrade)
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
            let Some(entry) = hub.live(&key) else {
                continue;
            };
            if let Some(event) = (entry.render)().await {
                entry.latest.send_replace(Arc::from(event));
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
    let gzip = crate::assets::accepts_gzip(request);
    let mut rx = entry.subscribe();
    rx.mark_changed();
    let state = Conn {
        entry,
        rx,
        shutdown,
        encoder: gzip
            .then(|| flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast())),
        closed: false,
    };
    let body = futures_util::stream::unfold(state, |mut conn| async move {
        if conn.closed {
            return None;
        }
        if *conn.shutdown.borrow() {
            return conn.end();
        }
        let text: Arc<str> = loop {
            tokio::select! {
                biased;
                changed = conn.shutdown.changed() => {
                    if changed.is_err() || *conn.shutdown.borrow_and_update() {
                        return conn.end();
                    }
                }
                changed = conn.rx.changed() => {
                    if changed.is_err() {
                        return None;
                    }
                    let latest = conn.rx.borrow_and_update().clone();
                    if !latest.is_empty() {
                        break latest;
                    }
                }
                () = tokio::time::sleep(KEEP_ALIVE_EVERY) => break Arc::from(KEEP_ALIVE),
            }
        };
        let bytes = conn.encode(text.as_bytes());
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
    /// Held so the hub keeps rendering this view while the connection is open.
    #[allow(dead_code)]
    entry: Arc<Watched>,
    rx: watch::Receiver<Arc<str>>,
    shutdown: watch::Receiver<bool>,
    encoder: Option<flate2::write::GzEncoder<Vec<u8>>>,
    /// Set once shutdown has produced its last frame (the gzip trailer, if any).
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
    fn end(&mut self) -> Option<(Result<Bytes, Infallible>, Conn)> {
        if self.closed {
            return None;
        }
        self.closed = true;
        let encoder = self.encoder.take()?;
        let bytes = encoder.finish().unwrap_or_default();
        if bytes.is_empty() {
            return None;
        }
        let conn = Conn {
            entry: Arc::clone(&self.entry),
            rx: self.rx.clone(),
            shutdown: self.shutdown.clone(),
            encoder: None,
            closed: true,
        };
        Some((Ok(Bytes::from(bytes)), conn))
    }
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
