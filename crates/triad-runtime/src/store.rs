//! The persistence port.

use std::future::Future;

use serde_json::Value;

/// An event to append, already serialized (`{"Deposited": {..}}`, serde external tagging).
#[derive(Clone, Debug, PartialEq)]
pub struct NewEvent {
    /// Variant name, e.g. `Deposited`.
    pub event_type: String,
    /// The serialized event.
    pub payload: Value,
}

/// An event read back from a stream.
#[derive(Clone, Debug, PartialEq)]
pub struct StoredEvent {
    /// 1-based position in the stream.
    pub version: u64,
    /// Variant name.
    pub event_type: String,
    /// The serialized event.
    pub payload: Value,
}

/// Who caused an event, copied from [`triad_core::Ctx`] at the moment it was stored.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EventMeta {
    /// Actor, when the caller set one.
    pub actor: Option<String>,
    /// Tenant, when the caller set one.
    pub tenant: Option<String>,
    /// Correlation id of the command that produced the event.
    pub correlation_id: Option<String>,
    /// Causation id, when a policy or process dispatched the command.
    pub causation_id: Option<String>,
}

/// An event about to be stored, including the schema version and metadata `NewEvent` does not carry.
///
/// [`NewEvent`] remains the small shape used by direct `append_events` callers; those writes are
/// recorded as schema version 1 with empty metadata. The runtime uses this type so a bumped
/// [`triad_core::EventDecl::version`] is what gets stored.
#[derive(Clone, Debug, PartialEq)]
pub struct EventWrite {
    /// Variant name, e.g. `Deposited`.
    pub event_type: String,
    /// The serialized event.
    pub payload: Value,
    /// [`triad_core::EventDecl::version`] at the time of the write.
    pub schema_version: u32,
    /// Actor, tenant and correlation copied from the command's context.
    pub meta: EventMeta,
}

impl EventWrite {
    /// A schema-version-1 write with no metadata, matching a [`NewEvent`].
    pub fn from_new(event: &NewEvent) -> Self {
        Self {
            event_type: event.event_type.clone(),
            payload: event.payload.clone(),
            schema_version: 1,
            meta: EventMeta::default(),
        }
    }
}

/// A stored event plus the schema version and metadata needed to upcast and to project.
#[derive(Clone, Debug, PartialEq)]
pub struct EnrichedEvent {
    /// 1-based position in the stream.
    pub version: u64,
    /// Variant name.
    pub event_type: String,
    /// The serialized event, as stored (not yet upcast).
    pub payload: Value,
    /// Schema version written with the event. Rows from before this column existed are 1.
    pub schema_version: u32,
    /// Stable id of this event.
    pub event_id: String,
    /// Actor, tenant and correlation stored with the event.
    pub meta: EventMeta,
}

/// One event in the global log, ordered by [`position`](Self::position) across every aggregate.
///
/// This is the read model for projections. Event-sourced and state-stored aggregates both append
/// here. State-stored events are not part of `load_events` (the state row is the source of truth).
#[derive(Clone, Debug, PartialEq)]
pub struct LogRecord {
    /// 1-based monotonic position in the whole store.
    pub position: u64,
    /// Stable id of this event.
    pub event_id: String,
    /// Aggregate name.
    pub aggregate: String,
    /// Aggregate instance id.
    pub stream_id: String,
    /// Stream version recorded for this event (see [`OutboxMessage::version`]).
    pub stream_version: u64,
    /// Schema version of `payload`.
    pub schema_version: u32,
    /// Variant name.
    pub event_type: String,
    /// The serialized event, as stored (not yet upcast).
    pub payload: Value,
    /// Actor, tenant and correlation stored with the event.
    pub meta: EventMeta,
}

/// A new id for one stored event. Unique within a process; not a parseable UUID.
#[must_use]
pub fn new_event_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{nanos:x}-{n:x}")
}

/// An event waiting in the outbox to be published (written in the same transaction as the
/// change that produced it).
#[derive(Clone, Debug, PartialEq)]
pub struct OutboxMessage {
    /// Monotonic outbox id.
    pub id: i64,
    /// Aggregate name, e.g. `Account`.
    pub aggregate: String,
    /// Aggregate instance id.
    pub stream_id: String,
    /// Version recorded for this event: its own stream version when event-sourced (unique per
    /// event), or the row's new version when state-stored (shared by the events of one save).
    /// Consumers should dedupe on [`id`](Self::id), which is stable across re-sends.
    pub version: u64,
    /// Variant name.
    pub event_type: String,
    /// The serialized event.
    pub payload: Value,
}

/// Store failures.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// Someone else changed the aggregate since it was loaded (optimistic concurrency).
    #[error("version conflict: expected version {expected}")]
    Conflict {
        /// The version the writer expected.
        expected: u64,
    },
    /// Anything else (connection, SQL, serialization).
    #[error("store error: {0}")]
    Backend(String),
}

/// Persistence port used by [`Runtime`](crate::Runtime).
///
/// Event-sourced aggregates use `load_events`/`append_events`; state-stored ones use
/// `load_state`/`save_state`. Both writes must also add the events to the outbox atomically.
/// Versions: an event stream's version is its event count; a state row's version counts saves.
pub trait Store: Send + Sync {
    /// All events of one stream, in order (empty if the stream does not exist).
    fn load_events(
        &self,
        aggregate: &str,
        id: &str,
    ) -> impl Future<Output = Result<Vec<StoredEvent>, StoreError>> + Send;

    /// Appends events if the stream is still at `expected_version`; returns the new version.
    fn append_events(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        events: &[NewEvent],
    ) -> impl Future<Output = Result<u64, StoreError>> + Send;

    /// The state row and its version, if any.
    fn load_state(
        &self,
        aggregate: &str,
        id: &str,
    ) -> impl Future<Output = Result<Option<(u64, Value)>, StoreError>> + Send;

    /// Saves the state if the row is still at `expected_version` (0 = must not exist) and adds
    /// `events` to the outbox; returns the new version.
    fn save_state(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        state: &Value,
        events: &[NewEvent],
    ) -> impl Future<Output = Result<u64, StoreError>> + Send;

    /// Up to `limit` unpublished outbox messages, oldest first. Stores shared by several
    /// processes should *claim* them for a short lease so concurrent relays do not publish the
    /// same row at the same time (Postgres: 30 s, `FOR UPDATE SKIP LOCKED`); rows that are not
    /// marked published become available again after the lease (at-least-once delivery).
    fn pending_outbox(
        &self,
        limit: u32,
    ) -> impl Future<Output = Result<Vec<OutboxMessage>, StoreError>> + Send;

    /// Marks outbox messages as published.
    fn mark_published(&self, ids: &[i64]) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Like [`append_events`](Self::append_events), storing each event's schema version and metadata.
    ///
    /// The default drops that extra information and calls `append_events`, so an older store still
    /// compiles. Events it writes are then read back as schema version 1.
    fn append_writes(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        events: &[EventWrite],
    ) -> impl Future<Output = Result<u64, StoreError>> + Send {
        let converted: Vec<NewEvent> = events.iter().map(EventWrite::as_new).collect();
        async move {
            self.append_events(aggregate, id, expected_version, &converted)
                .await
        }
    }

    /// Like [`save_state`](Self::save_state), storing schema versions and metadata on the events.
    fn save_state_writes(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        state: &Value,
        events: &[EventWrite],
    ) -> impl Future<Output = Result<u64, StoreError>> + Send {
        let state = state.clone();
        let converted: Vec<NewEvent> = events.iter().map(EventWrite::as_new).collect();
        async move {
            self.save_state(aggregate, id, expected_version, &state, &converted)
                .await
        }
    }

    /// [`load_events`](Self::load_events) plus schema version, event id and metadata.
    ///
    /// The default reports schema version 1 and empty metadata, which is what a store that
    /// predates those columns holds.
    fn load_enriched(
        &self,
        aggregate: &str,
        id: &str,
    ) -> impl Future<Output = Result<Vec<EnrichedEvent>, StoreError>> + Send {
        async move {
            let events = self.load_events(aggregate, id).await?;
            Ok(events
                .into_iter()
                .map(|event| EnrichedEvent {
                    version: event.version,
                    event_type: event.event_type,
                    payload: event.payload,
                    schema_version: 1,
                    event_id: String::new(),
                    meta: EventMeta::default(),
                })
                .collect())
        }
    }

    /// Events from the global log with `position > after_position`, oldest first, at most `limit`.
    ///
    /// The default fails: a store that cannot see a global order must say so, rather than look
    /// empty. [`MemoryStore`](crate::MemoryStore) and `PostgresStore` implement it.
    fn read_all(
        &self,
        after_position: u64,
        limit: u32,
    ) -> impl Future<Output = Result<Vec<LogRecord>, StoreError>> + Send {
        async move {
            let _ = (after_position, limit);
            Err(StoreError::Backend(
                "read_all is not implemented by this store".to_owned(),
            ))
        }
    }
}

impl EventWrite {
    fn as_new(&self) -> NewEvent {
        NewEvent {
            event_type: self.event_type.clone(),
            payload: self.payload.clone(),
        }
    }
}

impl<S: Store + ?Sized> Store for std::sync::Arc<S> {
    async fn load_events(&self, aggregate: &str, id: &str) -> Result<Vec<StoredEvent>, StoreError> {
        self.as_ref().load_events(aggregate, id).await
    }

    async fn append_events(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        events: &[NewEvent],
    ) -> Result<u64, StoreError> {
        self.as_ref()
            .append_events(aggregate, id, expected_version, events)
            .await
    }

    async fn load_state(
        &self,
        aggregate: &str,
        id: &str,
    ) -> Result<Option<(u64, Value)>, StoreError> {
        self.as_ref().load_state(aggregate, id).await
    }

    async fn save_state(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        state: &Value,
        events: &[NewEvent],
    ) -> Result<u64, StoreError> {
        self.as_ref()
            .save_state(aggregate, id, expected_version, state, events)
            .await
    }

    async fn pending_outbox(&self, limit: u32) -> Result<Vec<OutboxMessage>, StoreError> {
        self.as_ref().pending_outbox(limit).await
    }

    async fn mark_published(&self, ids: &[i64]) -> Result<(), StoreError> {
        self.as_ref().mark_published(ids).await
    }

    async fn append_writes(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        events: &[EventWrite],
    ) -> Result<u64, StoreError> {
        self.as_ref()
            .append_writes(aggregate, id, expected_version, events)
            .await
    }

    async fn save_state_writes(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        state: &Value,
        events: &[EventWrite],
    ) -> Result<u64, StoreError> {
        self.as_ref()
            .save_state_writes(aggregate, id, expected_version, state, events)
            .await
    }

    async fn load_enriched(
        &self,
        aggregate: &str,
        id: &str,
    ) -> Result<Vec<EnrichedEvent>, StoreError> {
        self.as_ref().load_enriched(aggregate, id).await
    }

    async fn read_all(
        &self,
        after_position: u64,
        limit: u32,
    ) -> Result<Vec<LogRecord>, StoreError> {
        self.as_ref().read_all(after_position, limit).await
    }
}
