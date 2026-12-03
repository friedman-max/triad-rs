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
}
