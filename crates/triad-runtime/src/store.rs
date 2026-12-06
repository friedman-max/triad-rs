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
    /// When the store recorded the event, milliseconds since the Unix epoch.
    ///
    /// `0` only on a record rebuilt from a set-aside row, which does not keep the original time.
    pub recorded_at_ms: i64,
}

/// A new id for one stored event: a UUIDv7 in its hyphenated text form.
///
/// UUIDv7 is unique across processes and replicas (74 random bits per millisecond) and sorts
/// roughly by creation time. The Postgres store enforces uniqueness with an index.
#[must_use]
pub fn new_event_id() -> String {
    uuid::Uuid::now_v7().to_string()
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
    /// The same idempotency key was used for a different command.
    #[error("idempotency key reused for a different command")]
    IdempotencyMismatch,
}

/// A successful command stored against an idempotency key.
#[derive(Clone, Debug, PartialEq)]
pub struct CachedCommand {
    /// The key the caller supplied.
    pub key: String,
    /// Stable serialization of the command that produced this result.
    pub fingerprint: String,
    /// Aggregate version after the command.
    pub version: u64,
    /// Externally tagged events, as a JSON array.
    pub events: Value,
    /// Aggregate state after the command.
    pub state: Value,
}

/// What a write that carries an idempotency key did.
#[derive(Clone, Debug, PartialEq)]
pub enum ApplyOutcome {
    /// The command was stored.
    Applied {
        /// Version after the write.
        version: u64,
    },
    /// This key was already committed; nothing new was written.
    Replayed(CachedCommand),
}

/// The idempotency record to store with a write. `version` is filled in by the store.
#[derive(Clone, Debug, PartialEq)]
pub struct IdempotencyWrite {
    /// Caller-supplied key.
    pub key: String,
    /// Stable serialization of the command.
    pub fingerprint: String,
    /// Externally tagged events, as a JSON array.
    pub events: Value,
    /// Aggregate state after the command.
    pub state: Value,
}

/// A command to run when `due_ms` is reached on the caller's clock.
#[derive(Clone, Debug, PartialEq)]
pub struct NewTimer {
    /// Stable id. Scheduling the same id twice is a no-op.
    pub id: String,
    /// Logical time, milliseconds since the Unix epoch.
    pub due_ms: i64,
    /// Aggregate the command targets.
    pub aggregate: String,
    /// Aggregate instance id.
    pub stream_id: String,
    /// Command JSON in serde's external tagging.
    pub command: Value,
}

/// A timer a scheduler has claimed and should execute.
#[derive(Clone, Debug, PartialEq)]
pub struct DueTimer {
    /// Stable id.
    pub id: String,
    /// Logical due time.
    pub due_ms: i64,
    /// Aggregate the command targets.
    pub aggregate: String,
    /// Aggregate instance id.
    pub stream_id: String,
    /// Command JSON in serde's external tagging.
    pub command: Value,
}

/// Persistence port used by [`Runtime`](crate::Runtime).
///
/// Event-sourced aggregates use `load_events`/`append_events`; state-stored ones use
/// `load_state`/`save_state`. Both writes must also add the events to the outbox atomically.
/// Versions: an event stream's version is its event count; a state row's version counts saves.
pub trait Store: Send + Sync {
    /// A wake-up signal for readers of the global log, or `None` if this store has none.
    ///
    /// The receiver's value is a hint (the newest log position the store knows of); treat a
    /// change only as "something was appended, catch up". Always read what changed through
    /// [`read_all`](Self::read_all) from your own cursor: a notification can be late, merged
    /// with others, or (in Postgres) arrive before an earlier transaction commits. Without a
    /// signal, poll `read_all`.
    ///
    /// [`MemoryStore`](crate::MemoryStore) signals after every write that adds log records
    /// and again after a projection batch commits. `PostgresStore` uses `LISTEN`/`NOTIFY`;
    /// a projection commit notifies on that same channel. The value is a wake-up, not a row.
    fn changes(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        None
    }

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

    /// The events of one stream with `version > after_version`, in order.
    ///
    /// The runtime's state cache uses this to bring a cached state up to date without reading
    /// the whole stream. The default loads everything and drops the prefix, so it is correct
    /// for any store; [`MemoryStore`](crate::MemoryStore) and `PostgresStore` read only the tail.
    fn load_enriched_after(
        &self,
        aggregate: &str,
        id: &str,
        after_version: u64,
    ) -> impl Future<Output = Result<Vec<EnrichedEvent>, StoreError>> + Send {
        async move {
            let mut events = self.load_enriched(aggregate, id).await?;
            events.retain(|event| event.version > after_version);
            Ok(events)
        }
    }

    /// Events from the global log with `position > after_position`, oldest first, at most `limit`.
    ///
    /// The default fails: a store that cannot see a global order must say so, rather than look
    /// empty. [`MemoryStore`](crate::MemoryStore) and `PostgresStore` implement it.
    ///
    /// `PostgresStore` stops before the first missing position. It skips that hole only once no
    /// transaction that could still fill it is running, and until then the page ends early (it
    /// may be empty). An empty or short page is not "caught up" while
    /// [`waiting_position`](Self::waiting_position) is `Some`: rows that have already committed
    /// can sit past the hole. A reader that stops on an empty page (a projection runner, an
    /// inline fold, a query that reads the whole log) must retry until that returns `None`.
    /// [`MemoryStore`](crate::MemoryStore) has no holes.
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

    /// Latest version of one stream, or `0` when this store has no such id.
    ///
    /// The id is exact. This is not a search of the aggregate. Event-sourced streams report
    /// the `stream_version` of the latest log row. A state row with no log events reports
    /// that row's version. The default fails. [`MemoryStore`](crate::MemoryStore) and
    /// `PostgresStore` implement it.
    fn stream_version(
        &self,
        aggregate: &str,
        id: &str,
    ) -> impl Future<Output = Result<u64, StoreError>> + Send {
        async move {
            let _ = (aggregate, id);
            Err(StoreError::Backend(
                "stream_version is not implemented by this store".into(),
            ))
        }
    }

    /// Streams of one aggregate, in stream-id order, one page at a time.
    ///
    /// Includes state-stored streams that have a state row and no log events. The default
    /// fails: a store that cannot see its streams must say so. [`MemoryStore`](crate::MemoryStore)
    /// and `PostgresStore` implement it.
    fn list_streams(
        &self,
        query: &crate::read::StreamQuery,
    ) -> impl Future<Output = Result<Vec<crate::read::StreamSummary>, StoreError>> + Send {
        async move {
            let _ = query;
            Err(StoreError::Backend(
                "list_streams is not implemented by this store".into(),
            ))
        }
    }

    /// Log rows matching `filter`, oldest position first, at most one page.
    ///
    /// This is the filtered page the dev dashboard reads. `PostgresStore` drops any row at or
    /// after an open hole and notes that hole, so [`gap_wait`](Self::gap_wait) reports it.
    /// A hole that no open transaction can fill is skipped. Projections keep using
    /// [`read_all`](Self::read_all), which waits and then continues. [`MemoryStore`](crate::MemoryStore)
    /// has no holes. The default fails. Both stores implement this method.
    fn read_filtered(
        &self,
        filter: &crate::read::LogFilter,
    ) -> impl Future<Output = Result<Vec<LogRecord>, StoreError>> + Send {
        async move {
            let _ = filter;
            Err(StoreError::Backend(
                "read_filtered is not implemented by this store".into(),
            ))
        }
    }

    /// Counts of matching log rows by recorded time.
    ///
    /// `buckets` is a request; the store uses at most [`crate::read::HISTOGRAM_CAP`].
    /// The position cursor on `filter` is honoured, so a chart of the whole selection passes
    /// `after_position: 0`. The default fails.
    fn log_histogram(
        &self,
        filter: &crate::read::LogFilter,
        buckets: u32,
    ) -> impl Future<Output = Result<crate::read::LogHistogram, StoreError>> + Send {
        async move {
            let _ = (filter, buckets);
            Err(StoreError::Backend(
                "log_histogram is not implemented by this store".into(),
            ))
        }
    }

    /// Distinct actors and tenants, for filter pickers. The default fails.
    fn log_facets(
        &self,
    ) -> impl Future<Output = Result<crate::read::LogFacets, StoreError>> + Send {
        async {
            Err(StoreError::Backend(
                "log_facets is not implemented by this store".into(),
            ))
        }
    }

    /// Lowest log position a reader of this store is waiting on, if a missing position might
    /// still be filled by an open transaction.
    ///
    /// `None` when nothing is waiting. [`MemoryStore`](crate::MemoryStore) always returns `None`:
    /// it assigns positions under one mutex, so its log cannot have a hole. `PostgresStore`
    /// returns the position it is stopped at. The list is kept in memory and found again from
    /// the caller's checkpoint after a restart.
    fn waiting_position(&self) -> Option<u64> {
        None
    }

    /// The position from [`waiting_position`](Self::waiting_position) and how long this process
    /// has been stopped on it.
    ///
    /// `None` when nothing is waiting. The duration is how long ago the hole was first noticed,
    /// not how long the blocking transaction has been open.
    fn gap_wait(&self) -> Option<(u64, std::time::Duration)> {
        None
    }

    /// Position a projection or policy named `name` has consumed. `0` when it has never run.
    fn read_checkpoint(&self, name: &str) -> impl Future<Output = Result<u64, StoreError>> + Send {
        async move {
            let _ = name;
            Err(StoreError::Backend(
                "checkpoints are not implemented by this store".into(),
            ))
        }
    }

    /// Records the position a projection or policy has consumed.
    fn write_checkpoint(
        &self,
        name: &str,
        position: u64,
    ) -> impl Future<Output = Result<(), StoreError>> + Send {
        async move {
            let _ = (name, position);
            Err(StoreError::Backend(
                "checkpoints are not implemented by this store".into(),
            ))
        }
    }

    /// Highest global log position, or `0` when the log is empty.
    fn log_head(&self) -> impl Future<Output = Result<u64, StoreError>> + Send {
        async {
            Err(StoreError::Backend(
                "log_head is not implemented by this store".into(),
            ))
        }
    }

    /// The stored result for this key, if any.
    fn lookup_idempotency(
        &self,
        aggregate: &str,
        id: &str,
        key: &str,
    ) -> impl Future<Output = Result<Option<CachedCommand>, StoreError>> + Send {
        async move {
            let _ = (aggregate, id, key);
            Err(StoreError::Backend(
                "idempotency is not implemented by this store".into(),
            ))
        }
    }

    /// Appends events and the idempotency row in one transaction.
    fn append_idempotent(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        events: &[EventWrite],
        idempotency: &IdempotencyWrite,
    ) -> impl Future<Output = Result<ApplyOutcome, StoreError>> + Send {
        let _ = (aggregate, id, expected_version, events, idempotency);
        async {
            Err(StoreError::Backend(
                "idempotency is not implemented by this store".into(),
            ))
        }
    }

    /// Saves state and the idempotency row in one transaction.
    fn save_state_idempotent(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        state: &Value,
        events: &[EventWrite],
        idempotency: &IdempotencyWrite,
    ) -> impl Future<Output = Result<ApplyOutcome, StoreError>> + Send {
        let _ = (aggregate, id, expected_version, state, events, idempotency);
        async {
            Err(StoreError::Backend(
                "idempotency is not implemented by this store".into(),
            ))
        }
    }

    /// Records a no-op command against an idempotency key (no events were produced).
    fn remember_idempotency(
        &self,
        aggregate: &str,
        id: &str,
        cached: &CachedCommand,
    ) -> impl Future<Output = Result<ApplyOutcome, StoreError>> + Send {
        let _ = (aggregate, id, cached);
        async {
            Err(StoreError::Backend(
                "idempotency is not implemented by this store".into(),
            ))
        }
    }

    /// Stores a timer. The same `id` is ignored if it is already stored.
    fn schedule_timer(
        &self,
        timer: &NewTimer,
    ) -> impl Future<Output = Result<(), StoreError>> + Send {
        let _ = timer;
        async {
            Err(StoreError::Backend(
                "timers are not implemented by this store".into(),
            ))
        }
    }

    /// Claims due timers until `now_ms + lease_ms` on the caller's clock.
    fn claim_due_timers(
        &self,
        now_ms: i64,
        lease_ms: i64,
        limit: u32,
    ) -> impl Future<Output = Result<Vec<DueTimer>, StoreError>> + Send {
        async move {
            let _ = (now_ms, lease_ms, limit);
            Err(StoreError::Backend(
                "timers are not implemented by this store".into(),
            ))
        }
    }

    /// Marks a timer completed so it is not claimed again.
    fn complete_timer(&self, id: &str) -> impl Future<Output = Result<(), StoreError>> + Send {
        async move {
            let _ = id;
            Err(StoreError::Backend(
                "timers are not implemented by this store".into(),
            ))
        }
    }

    /// `true` when this store can persist declared projections.
    ///
    /// [`MemoryStore`](crate::MemoryStore) and `PostgresStore` do. The default does not, so a
    /// wrapper that has not forwarded the projection methods stays explicit.
    fn projections_enabled(&self) -> bool {
        false
    }

    /// Tries to become the only runner of this projection version.
    ///
    /// Postgres takes a session advisory lock on a dedicated connection. Memory uses a flag.
    /// `Ok(false)` means another runner holds it. The default reports that projections are absent.
    fn projection_try_lock(
        &self,
        name: &str,
        version: u32,
        holder: &str,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send {
        async move {
            let _ = (name, version, holder);
            Err(not_projection())
        }
    }

    /// Releases a lock taken by [`projection_try_lock`](Self::projection_try_lock).
    fn projection_unlock(
        &self,
        name: &str,
        version: u32,
        holder: &str,
    ) -> impl Future<Output = Result<(), StoreError>> + Send {
        async move {
            let _ = (name, version, holder);
            Err(not_projection())
        }
    }

    /// Progress rows for one projection, every version.
    fn projection_metas(
        &self,
        name: &str,
    ) -> impl Future<Output = Result<Vec<crate::projection::ProjectionMeta>, StoreError>> + Send
    {
        async move {
            let _ = name;
            Err(not_projection())
        }
    }

    /// Every projection's progress rows, for the dev dashboard.
    fn projection_statuses(
        &self,
    ) -> impl Future<Output = Result<Vec<crate::projection::ProjectionMeta>, StoreError>> + Send
    {
        async move { Err(not_projection()) }
    }

    /// Inserts or replaces the progress row. Does not touch projection rows.
    fn projection_upsert_meta(
        &self,
        meta: &crate::projection::ProjectionMeta,
    ) -> impl Future<Output = Result<(), StoreError>> + Send {
        async move {
            let _ = meta;
            Err(not_projection())
        }
    }

    /// Writes rows, set-aside events and the checkpoint in one transaction.
    ///
    /// `Ok(false)` means the checkpoint moved since `expected_position` (someone else committed);
    /// nothing was written. `Ok(true)` means the checkpoint is now `new_position`.
    fn projection_commit(
        &self,
        commit: &crate::projection::ProjectionCommit,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send {
        async move {
            let _ = commit;
            Err(not_projection())
        }
    }

    /// One stored row, or `None` when it is absent. `table` is `Some` for a dedicated SQL table.
    fn projection_row(
        &self,
        name: &str,
        version: u32,
        key: &str,
        table: Option<&str>,
    ) -> impl Future<Output = Result<Option<serde_json::Value>, StoreError>> + Send {
        async move {
            let _ = (name, version, key, table);
            Err(not_projection())
        }
    }

    /// Every row of one projection version.
    fn projection_rows(
        &self,
        name: &str,
        version: u32,
        table: Option<&str>,
    ) -> impl Future<Output = Result<Vec<(String, serde_json::Value)>, StoreError>> + Send {
        async move {
            let _ = (name, version, table);
            Err(not_projection())
        }
    }

    /// One page of a projection's rows, in row-key order, optionally filtered by a substring.
    ///
    /// The default loads [`projection_rows`](Self::projection_rows) and pages that. Stores with
    /// a large table override it and push the limit into the query.
    fn projection_rows_page(
        &self,
        query: &crate::read::ProjectionRowsQuery,
    ) -> impl Future<Output = Result<Vec<(String, serde_json::Value)>, StoreError>> + Send {
        let name = query.name.clone();
        let version = query.version;
        let table = query.table.clone();
        let owned = query.clone();
        async move {
            let rows = self
                .projection_rows(&name, version, table.as_deref())
                .await?;
            Ok(crate::read::page_projection_rows(rows, &owned))
        }
    }

    /// Set-aside events that are not dropped, oldest first.
    fn projection_aside(
        &self,
        name: &str,
        version: u32,
    ) -> impl Future<Output = Result<Vec<crate::projection::AsideEvent>, StoreError>> + Send {
        async move {
            let _ = (name, version);
            Err(not_projection())
        }
    }

    /// Creates the table, or changes it to match `columns` when `mode` allows.
    ///
    /// A name starting with `triad_` is refused. An existing table the store did not create
    /// is not altered.
    fn projection_prepare_table(
        &self,
        table: &str,
        columns: &[triad_core::ColumnDef],
        mode: crate::projection::TableMigrate,
    ) -> impl Future<Output = Result<crate::projection::PrepareOutcome, StoreError>> + Send {
        async move {
            let _ = (table, columns, mode);
            Err(not_projection())
        }
    }

    /// Deletes every row and set-aside event for this version and sets the checkpoint to 0.
    fn projection_reset(
        &self,
        name: &str,
        version: u32,
        table: Option<&str>,
        schema_hash: &str,
    ) -> impl Future<Output = Result<(), StoreError>> + Send {
        async move {
            let _ = (name, version, table, schema_hash);
            Err(not_projection())
        }
    }
}

fn not_projection() -> StoreError {
    StoreError::Backend("projections are not implemented by this store".to_owned())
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
    fn changes(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        self.as_ref().changes()
    }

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

    async fn load_enriched_after(
        &self,
        aggregate: &str,
        id: &str,
        after_version: u64,
    ) -> Result<Vec<EnrichedEvent>, StoreError> {
        self.as_ref()
            .load_enriched_after(aggregate, id, after_version)
            .await
    }

    async fn read_all(
        &self,
        after_position: u64,
        limit: u32,
    ) -> Result<Vec<LogRecord>, StoreError> {
        self.as_ref().read_all(after_position, limit).await
    }

    async fn stream_version(&self, aggregate: &str, id: &str) -> Result<u64, StoreError> {
        self.as_ref().stream_version(aggregate, id).await
    }

    async fn list_streams(
        &self,
        query: &crate::read::StreamQuery,
    ) -> Result<Vec<crate::read::StreamSummary>, StoreError> {
        self.as_ref().list_streams(query).await
    }

    async fn read_filtered(
        &self,
        filter: &crate::read::LogFilter,
    ) -> Result<Vec<LogRecord>, StoreError> {
        self.as_ref().read_filtered(filter).await
    }

    async fn log_histogram(
        &self,
        filter: &crate::read::LogFilter,
        buckets: u32,
    ) -> Result<crate::read::LogHistogram, StoreError> {
        self.as_ref().log_histogram(filter, buckets).await
    }

    async fn log_facets(&self) -> Result<crate::read::LogFacets, StoreError> {
        self.as_ref().log_facets().await
    }

    fn waiting_position(&self) -> Option<u64> {
        self.as_ref().waiting_position()
    }

    fn gap_wait(&self) -> Option<(u64, std::time::Duration)> {
        self.as_ref().gap_wait()
    }

    async fn read_checkpoint(&self, name: &str) -> Result<u64, StoreError> {
        self.as_ref().read_checkpoint(name).await
    }

    async fn write_checkpoint(&self, name: &str, position: u64) -> Result<(), StoreError> {
        self.as_ref().write_checkpoint(name, position).await
    }

    async fn log_head(&self) -> Result<u64, StoreError> {
        self.as_ref().log_head().await
    }

    async fn lookup_idempotency(
        &self,
        aggregate: &str,
        id: &str,
        key: &str,
    ) -> Result<Option<CachedCommand>, StoreError> {
        self.as_ref().lookup_idempotency(aggregate, id, key).await
    }

    async fn append_idempotent(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        events: &[EventWrite],
        idempotency: &IdempotencyWrite,
    ) -> Result<ApplyOutcome, StoreError> {
        self.as_ref()
            .append_idempotent(aggregate, id, expected_version, events, idempotency)
            .await
    }

    async fn save_state_idempotent(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        state: &Value,
        events: &[EventWrite],
        idempotency: &IdempotencyWrite,
    ) -> Result<ApplyOutcome, StoreError> {
        self.as_ref()
            .save_state_idempotent(aggregate, id, expected_version, state, events, idempotency)
            .await
    }

    async fn remember_idempotency(
        &self,
        aggregate: &str,
        id: &str,
        cached: &CachedCommand,
    ) -> Result<ApplyOutcome, StoreError> {
        self.as_ref()
            .remember_idempotency(aggregate, id, cached)
            .await
    }

    async fn schedule_timer(&self, timer: &NewTimer) -> Result<(), StoreError> {
        self.as_ref().schedule_timer(timer).await
    }

    async fn claim_due_timers(
        &self,
        now_ms: i64,
        lease_ms: i64,
        limit: u32,
    ) -> Result<Vec<DueTimer>, StoreError> {
        self.as_ref()
            .claim_due_timers(now_ms, lease_ms, limit)
            .await
    }

    async fn complete_timer(&self, id: &str) -> Result<(), StoreError> {
        self.as_ref().complete_timer(id).await
    }

    fn projections_enabled(&self) -> bool {
        self.as_ref().projections_enabled()
    }

    async fn projection_try_lock(
        &self,
        name: &str,
        version: u32,
        holder: &str,
    ) -> Result<bool, StoreError> {
        self.as_ref()
            .projection_try_lock(name, version, holder)
            .await
    }

    async fn projection_unlock(
        &self,
        name: &str,
        version: u32,
        holder: &str,
    ) -> Result<(), StoreError> {
        self.as_ref().projection_unlock(name, version, holder).await
    }

    async fn projection_metas(
        &self,
        name: &str,
    ) -> Result<Vec<crate::projection::ProjectionMeta>, StoreError> {
        self.as_ref().projection_metas(name).await
    }

    async fn projection_statuses(
        &self,
    ) -> Result<Vec<crate::projection::ProjectionMeta>, StoreError> {
        self.as_ref().projection_statuses().await
    }

    async fn projection_upsert_meta(
        &self,
        meta: &crate::projection::ProjectionMeta,
    ) -> Result<(), StoreError> {
        self.as_ref().projection_upsert_meta(meta).await
    }

    async fn projection_commit(
        &self,
        commit: &crate::projection::ProjectionCommit,
    ) -> Result<bool, StoreError> {
        self.as_ref().projection_commit(commit).await
    }

    async fn projection_row(
        &self,
        name: &str,
        version: u32,
        key: &str,
        table: Option<&str>,
    ) -> Result<Option<serde_json::Value>, StoreError> {
        self.as_ref()
            .projection_row(name, version, key, table)
            .await
    }

    async fn projection_rows(
        &self,
        name: &str,
        version: u32,
        table: Option<&str>,
    ) -> Result<Vec<(String, serde_json::Value)>, StoreError> {
        self.as_ref().projection_rows(name, version, table).await
    }

    async fn projection_rows_page(
        &self,
        query: &crate::read::ProjectionRowsQuery,
    ) -> Result<Vec<(String, serde_json::Value)>, StoreError> {
        self.as_ref().projection_rows_page(query).await
    }

    async fn projection_aside(
        &self,
        name: &str,
        version: u32,
    ) -> Result<Vec<crate::projection::AsideEvent>, StoreError> {
        self.as_ref().projection_aside(name, version).await
    }

    async fn projection_prepare_table(
        &self,
        table: &str,
        columns: &[triad_core::ColumnDef],
        mode: crate::projection::TableMigrate,
    ) -> Result<crate::projection::PrepareOutcome, StoreError> {
        self.as_ref()
            .projection_prepare_table(table, columns, mode)
            .await
    }

    async fn projection_reset(
        &self,
        name: &str,
        version: u32,
        table: Option<&str>,
        schema_hash: &str,
    ) -> Result<(), StoreError> {
        self.as_ref()
            .projection_reset(name, version, table, schema_hash)
            .await
    }
}
