//! In-process store for tests and local runs. Not durable.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::Value;
use triad_core::ColumnDef;

use crate::projection::{AsideEvent, PrepareOutcome, ProjectionCommit, ProjectionMeta};
use crate::read::{
    self, LogFacets, LogFilter, LogHistogram, ProjectionRowsQuery, StreamQuery, StreamSummary,
};
use crate::store::{
    ApplyOutcome, CachedCommand, DueTimer, EnrichedEvent, EventWrite, IdempotencyWrite, LogRecord,
    NewEvent, NewTimer, OutboxMessage, Store, StoreError, StoredEvent, new_event_id,
};

type Key = (String, String);

#[derive(Default)]
struct Inner {
    streams: HashMap<Key, Vec<EnrichedEvent>>,
    states: HashMap<Key, (u64, Value)>,
    outbox: Vec<(OutboxMessage, bool)>,
    log: Vec<LogRecord>,
    checkpoints: HashMap<String, u64>,
    idempotency: HashMap<(String, String, String), CachedCommand>,
    timers: Vec<TimerRow>,
    /// Woken with the newest log position after every write that adds log records,
    /// and again after a projection batch commits. The value is a hint; listeners re-read.
    changes: tokio::sync::watch::Sender<u64>,
    /// When set, writes do not wake `changes`. [`MemoryStore::wake`] still does.
    silence_changes: bool,
    projection_meta: HashMap<(String, u32), ProjectionMeta>,
    projection_rows: HashMap<(String, u32, String), Value>,
    projection_aside: HashMap<(String, u32), Vec<AsideEvent>>,
    projection_locks: HashMap<(String, u32), String>,
    projection_tables: HashMap<String, Vec<ColumnDef>>,
}

struct TimerRow {
    timer: DueTimer,
    claimed_until_ms: Option<i64>,
    completed: bool,
}

/// A [`Store`] kept in memory behind a mutex. Same concurrency rules as the Postgres store.
#[derive(Default)]
pub struct MemoryStore {
    inner: Mutex<Inner>,
}

impl MemoryStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Inner>, StoreError> {
        self.inner
            .lock()
            .map_err(|_| StoreError::Backend("memory store mutex poisoned".to_owned()))
    }

    /// When `false`, appends and projection commits do not wake [`Store::changes`] listeners.
    /// [`wake`](Self::wake) still does. A live query re-runs on the next wake, so a dropped
    /// notification does not leave it showing an old answer.
    pub fn set_change_notifications(&self, enabled: bool) {
        if let Ok(mut inner) = self.lock() {
            inner.silence_changes = !enabled;
        }
    }

    /// Wakes [`Store::changes`] listeners. The value is not a row: callers re-read.
    pub fn wake(&self) {
        if let Ok(inner) = self.lock() {
            let current = *inner.changes.borrow();
            inner.changes.send_replace(current);
        }
    }
}

fn key(aggregate: &str, id: &str) -> Key {
    (aggregate.to_owned(), id.to_owned())
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn to_stored(event: &EnrichedEvent) -> StoredEvent {
    StoredEvent {
        version: event.version,
        event_type: event.event_type.clone(),
        payload: event.payload.clone(),
    }
}

/// Adds one outbox row and one global-log row per event. `event_ids[i]` is the id for `events[i]`.
fn push_recorded(
    inner: &mut Inner,
    aggregate: &str,
    id: &str,
    versions: &[u64],
    events: &[EventWrite],
    event_ids: &[String],
) {
    for ((event, &version), event_id) in events.iter().zip(versions).zip(event_ids) {
        let next_id = i64::try_from(inner.outbox.len()).unwrap_or(i64::MAX) + 1;
        inner.outbox.push((
            OutboxMessage {
                id: next_id,
                aggregate: aggregate.to_owned(),
                stream_id: id.to_owned(),
                version,
                event_type: event.event_type.clone(),
                payload: event.payload.clone(),
            },
            false,
        ));
        let position = u64::try_from(inner.log.len()).unwrap_or(u64::MAX) + 1;
        inner.log.push(LogRecord {
            position,
            event_id: event_id.clone(),
            aggregate: aggregate.to_owned(),
            stream_id: id.to_owned(),
            stream_version: version,
            schema_version: event.schema_version,
            event_type: event.event_type.clone(),
            payload: event.payload.clone(),
            meta: event.meta.clone(),
            recorded_at_ms: now_ms(),
        });
    }
    if !events.is_empty() {
        wake_changes(inner);
    }
}

fn wake_changes(inner: &Inner) {
    if inner.silence_changes {
        return;
    }
    let head = u64::try_from(inner.log.len()).unwrap_or(u64::MAX);
    inner.changes.send_replace(head);
}

impl Store for MemoryStore {
    fn changes(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        self.lock().ok().map(|inner| inner.changes.subscribe())
    }

    async fn load_events(&self, aggregate: &str, id: &str) -> Result<Vec<StoredEvent>, StoreError> {
        Ok(self
            .lock()?
            .streams
            .get(&key(aggregate, id))
            .map(|events| events.iter().map(to_stored).collect())
            .unwrap_or_default())
    }

    async fn append_events(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        events: &[NewEvent],
    ) -> Result<u64, StoreError> {
        let writes: Vec<EventWrite> = events.iter().map(EventWrite::from_new).collect();
        self.append_writes(aggregate, id, expected_version, &writes)
            .await
    }

    async fn load_state(
        &self,
        aggregate: &str,
        id: &str,
    ) -> Result<Option<(u64, Value)>, StoreError> {
        Ok(self.lock()?.states.get(&key(aggregate, id)).cloned())
    }

    async fn save_state(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        state: &Value,
        events: &[NewEvent],
    ) -> Result<u64, StoreError> {
        let writes: Vec<EventWrite> = events.iter().map(EventWrite::from_new).collect();
        self.save_state_writes(aggregate, id, expected_version, state, &writes)
            .await
    }

    async fn pending_outbox(&self, limit: u32) -> Result<Vec<OutboxMessage>, StoreError> {
        Ok(self
            .lock()?
            .outbox
            .iter()
            .filter(|(_, published)| !published)
            .take(limit as usize)
            .map(|(message, _)| message.clone())
            .collect())
    }

    async fn mark_published(&self, ids: &[i64]) -> Result<(), StoreError> {
        let mut inner = self.lock()?;
        for (message, published) in &mut inner.outbox {
            if ids.contains(&message.id) {
                *published = true;
            }
        }
        Ok(())
    }

    async fn append_writes(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        events: &[EventWrite],
    ) -> Result<u64, StoreError> {
        let mut inner = self.lock()?;
        let event_ids: Vec<String> = events.iter().map(|_| new_event_id()).collect();
        let (version, versions) = {
            let stream = inner.streams.entry(key(aggregate, id)).or_default();
            let current = u64::try_from(stream.len()).unwrap_or(u64::MAX);
            if current != expected_version {
                return Err(StoreError::Conflict {
                    expected: expected_version,
                });
            }
            for (offset, (event, event_id)) in events.iter().zip(&event_ids).enumerate() {
                let version = current + u64::try_from(offset).unwrap_or(0) + 1;
                stream.push(EnrichedEvent {
                    version,
                    event_type: event.event_type.clone(),
                    payload: event.payload.clone(),
                    schema_version: event.schema_version,
                    event_id: event_id.clone(),
                    meta: event.meta.clone(),
                });
            }
            let version = u64::try_from(stream.len()).unwrap_or(u64::MAX);
            let versions: Vec<u64> = (current + 1..=version).collect();
            (version, versions)
        };
        push_recorded(&mut inner, aggregate, id, &versions, events, &event_ids);
        Ok(version)
    }

    async fn save_state_writes(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        state: &Value,
        events: &[EventWrite],
    ) -> Result<u64, StoreError> {
        let mut inner = self.lock()?;
        let current = inner
            .states
            .get(&key(aggregate, id))
            .map_or(0, |(version, _)| *version);
        if current != expected_version {
            return Err(StoreError::Conflict {
                expected: expected_version,
            });
        }
        let version = current + 1;
        inner
            .states
            .insert(key(aggregate, id), (version, state.clone()));
        let event_ids: Vec<String> = events.iter().map(|_| new_event_id()).collect();
        push_recorded(
            &mut inner,
            aggregate,
            id,
            &vec![version; events.len()],
            events,
            &event_ids,
        );
        Ok(version)
    }

    async fn load_enriched(
        &self,
        aggregate: &str,
        id: &str,
    ) -> Result<Vec<EnrichedEvent>, StoreError> {
        Ok(self
            .lock()?
            .streams
            .get(&key(aggregate, id))
            .cloned()
            .unwrap_or_default())
    }

    async fn load_enriched_after(
        &self,
        aggregate: &str,
        id: &str,
        after_version: u64,
    ) -> Result<Vec<EnrichedEvent>, StoreError> {
        let inner = self.lock()?;
        let Some(stream) = inner.streams.get(&key(aggregate, id)) else {
            return Ok(Vec::new());
        };
        let skip = usize::try_from(after_version).unwrap_or(usize::MAX);
        Ok(stream.iter().skip(skip).cloned().collect())
    }

    // Positions are assigned under this store's mutex, in the order the write commits, so the
    // log cannot have a hole. `PostgresStore` can: a sequence number is taken before the
    // transaction commits, and its `read_all` waits at that hole instead. Nothing to change here.
    async fn read_all(
        &self,
        after_position: u64,
        limit: u32,
    ) -> Result<Vec<LogRecord>, StoreError> {
        Ok(self
            .lock()?
            .log
            .iter()
            .filter(|record| record.position > after_position)
            .take(limit as usize)
            .cloned()
            .collect())
    }

    async fn stream_version(&self, aggregate: &str, id: &str) -> Result<u64, StoreError> {
        let inner = self.lock()?;
        let mut version = inner
            .states
            .get(&key(aggregate, id))
            .map(|(version, _)| *version)
            .unwrap_or(0);
        for record in &inner.log {
            if record.aggregate == aggregate && record.stream_id == id {
                version = version.max(record.stream_version);
            }
        }
        Ok(version)
    }

    async fn list_streams(&self, query: &StreamQuery) -> Result<Vec<StreamSummary>, StoreError> {
        let inner = self.lock()?;
        let mut by_id: std::collections::BTreeMap<String, StreamSummary> =
            std::collections::BTreeMap::new();
        for record in &inner.log {
            if record.aggregate != query.aggregate {
                continue;
            }
            let summary = by_id
                .entry(record.stream_id.clone())
                .or_insert_with(|| StreamSummary {
                    aggregate: record.aggregate.clone(),
                    id: record.stream_id.clone(),
                    version: 0,
                    last_event: None,
                    updated_at_ms: 0,
                    position: 0,
                });
            if record.position >= summary.position {
                summary.version = record.stream_version;
                summary.last_event = Some(record.event_type.clone());
                summary.updated_at_ms = record.recorded_at_ms;
                summary.position = record.position;
            }
        }
        for ((aggregate, id), (version, _)) in &inner.states {
            if aggregate != &query.aggregate {
                continue;
            }
            by_id.entry(id.clone()).or_insert_with(|| StreamSummary {
                aggregate: aggregate.clone(),
                id: id.clone(),
                version: *version,
                last_event: None,
                updated_at_ms: 0,
                position: 0,
            });
        }
        let needle = query.search.to_ascii_lowercase();
        let limit = read::page_limit(query.limit) as usize;
        Ok(by_id
            .into_values()
            .filter(|summary| {
                (query.after_id.is_empty() || summary.id.as_str() > query.after_id.as_str())
                    && (needle.is_empty() || summary.id.to_ascii_lowercase().contains(&needle))
            })
            .take(limit)
            .collect())
    }

    async fn read_filtered(&self, filter: &LogFilter) -> Result<Vec<LogRecord>, StoreError> {
        let limit = read::page_limit(filter.limit) as usize;
        Ok(self
            .lock()?
            .log
            .iter()
            .filter(|record| read::log_matches(record, filter))
            .take(limit)
            .cloned()
            .collect())
    }

    async fn log_histogram(
        &self,
        filter: &LogFilter,
        buckets: u32,
    ) -> Result<LogHistogram, StoreError> {
        let times: Vec<i64> = self
            .lock()?
            .log
            .iter()
            .filter(|record| read::log_matches(record, filter))
            .map(|record| record.recorded_at_ms)
            .collect();
        Ok(LogHistogram {
            buckets: read::histogram(&times, buckets),
            truncated: false,
        })
    }

    async fn log_facets(&self) -> Result<LogFacets, StoreError> {
        let inner = self.lock()?;
        let mut actors = Vec::new();
        let mut tenants = Vec::new();
        for record in &inner.log {
            if let Some(actor) = record.meta.actor.clone() {
                if !actors.contains(&actor) {
                    actors.push(actor);
                }
            }
            if let Some(tenant) = record.meta.tenant.clone() {
                if !tenants.contains(&tenant) {
                    tenants.push(tenant);
                }
            }
        }
        actors.sort();
        tenants.sort();
        actors.truncate(200);
        tenants.truncate(200);
        Ok(LogFacets { actors, tenants })
    }

    async fn read_checkpoint(&self, name: &str) -> Result<u64, StoreError> {
        Ok(self.lock()?.checkpoints.get(name).copied().unwrap_or(0))
    }

    async fn write_checkpoint(&self, name: &str, position: u64) -> Result<(), StoreError> {
        self.lock()?.checkpoints.insert(name.to_owned(), position);
        Ok(())
    }

    async fn log_head(&self) -> Result<u64, StoreError> {
        Ok(self
            .lock()?
            .log
            .last()
            .map(|record| record.position)
            .unwrap_or(0))
    }

    async fn lookup_idempotency(
        &self,
        aggregate: &str,
        id: &str,
        key: &str,
    ) -> Result<Option<CachedCommand>, StoreError> {
        Ok(self
            .lock()?
            .idempotency
            .get(&idem_key(aggregate, id, key))
            .cloned())
    }

    async fn append_idempotent(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        events: &[EventWrite],
        idempotency: &IdempotencyWrite,
    ) -> Result<ApplyOutcome, StoreError> {
        let mut inner = self.lock()?;
        if let Some(outcome) = existing_idem(&inner, aggregate, id, idempotency)? {
            return Ok(outcome);
        }
        let version = append_locked(&mut inner, aggregate, id, expected_version, events)?;
        remember_locked(&mut inner, aggregate, id, idempotency, version);
        Ok(ApplyOutcome::Applied { version })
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
        let mut inner = self.lock()?;
        if let Some(outcome) = existing_idem(&inner, aggregate, id, idempotency)? {
            return Ok(outcome);
        }
        let version = save_locked(&mut inner, aggregate, id, expected_version, state, events)?;
        remember_locked(&mut inner, aggregate, id, idempotency, version);
        Ok(ApplyOutcome::Applied { version })
    }

    async fn remember_idempotency(
        &self,
        aggregate: &str,
        id: &str,
        cached: &CachedCommand,
    ) -> Result<ApplyOutcome, StoreError> {
        let mut inner = self.lock()?;
        let write = IdempotencyWrite {
            key: cached.key.clone(),
            fingerprint: cached.fingerprint.clone(),
            events: cached.events.clone(),
            state: cached.state.clone(),
        };
        if let Some(outcome) = existing_idem(&inner, aggregate, id, &write)? {
            return Ok(outcome);
        }
        inner
            .idempotency
            .insert(idem_key(aggregate, id, &cached.key), cached.clone());
        Ok(ApplyOutcome::Applied {
            version: cached.version,
        })
    }

    async fn schedule_timer(&self, timer: &NewTimer) -> Result<(), StoreError> {
        let mut inner = self.lock()?;
        if inner.timers.iter().any(|row| row.timer.id == timer.id) {
            return Ok(());
        }
        inner.timers.push(TimerRow {
            timer: DueTimer {
                id: timer.id.clone(),
                due_ms: timer.due_ms,
                aggregate: timer.aggregate.clone(),
                stream_id: timer.stream_id.clone(),
                command: timer.command.clone(),
            },
            claimed_until_ms: None,
            completed: false,
        });
        Ok(())
    }

    async fn claim_due_timers(
        &self,
        now_ms: i64,
        lease_ms: i64,
        limit: u32,
    ) -> Result<Vec<DueTimer>, StoreError> {
        let mut inner = self.lock()?;
        let mut claimed = Vec::new();
        for row in &mut inner.timers {
            if claimed.len() == limit as usize {
                break;
            }
            let lease_open = row.claimed_until_ms.is_none_or(|until| until <= now_ms);
            if !row.completed && row.timer.due_ms <= now_ms && lease_open {
                row.claimed_until_ms = Some(now_ms.saturating_add(lease_ms));
                claimed.push(row.timer.clone());
            }
        }
        Ok(claimed)
    }

    fn projections_enabled(&self) -> bool {
        true
    }

    async fn projection_try_lock(
        &self,
        name: &str,
        version: u32,
        holder: &str,
    ) -> Result<bool, StoreError> {
        let mut inner = self.lock()?;
        let key = (name.to_owned(), version);
        match inner.projection_locks.get(&key) {
            Some(current) if current == holder => Ok(true),
            Some(_) => Ok(false),
            None => {
                inner.projection_locks.insert(key, holder.to_owned());
                Ok(true)
            }
        }
    }

    async fn projection_unlock(
        &self,
        name: &str,
        version: u32,
        holder: &str,
    ) -> Result<(), StoreError> {
        let mut inner = self.lock()?;
        let key = (name.to_owned(), version);
        if inner
            .projection_locks
            .get(&key)
            .is_some_and(|current| current == holder)
        {
            inner.projection_locks.remove(&key);
        }
        Ok(())
    }

    async fn projection_metas(&self, name: &str) -> Result<Vec<ProjectionMeta>, StoreError> {
        let inner = self.lock()?;
        Ok(inner
            .projection_meta
            .values()
            .filter(|meta| meta.name == name)
            .cloned()
            .collect())
    }

    async fn projection_statuses(&self) -> Result<Vec<ProjectionMeta>, StoreError> {
        Ok(self.lock()?.projection_meta.values().cloned().collect())
    }

    async fn projection_upsert_meta(&self, meta: &ProjectionMeta) -> Result<(), StoreError> {
        // First writer inserts. A later caller must not rewind `position`.
        self.lock()?
            .projection_meta
            .entry((meta.name.clone(), meta.version))
            .or_insert_with(|| meta.clone());
        Ok(())
    }

    async fn projection_commit(&self, commit: &ProjectionCommit) -> Result<bool, StoreError> {
        let mut inner = self.lock()?;
        let key = (commit.name.clone(), commit.version);
        let current = inner
            .projection_meta
            .get(&key)
            .map(|meta| meta.position)
            .unwrap_or(0);
        if current != commit.expected_position {
            return Ok(false);
        }
        for (row_key, value) in &commit.rows {
            let slot = (commit.name.clone(), commit.version, row_key.clone());
            match value {
                Some(doc) => {
                    inner.projection_rows.insert(slot, doc.clone());
                }
                None => {
                    inner.projection_rows.remove(&slot);
                }
            }
        }
        let aside = inner.projection_aside.entry(key.clone()).or_default();
        aside.retain(|event| !commit.clear_aside.contains(&event.position));
        for event in &commit.aside {
            if let Some(existing) = aside.iter_mut().find(|row| row.position == event.position) {
                *existing = event.clone();
            } else {
                aside.push(event.clone());
            }
        }
        if commit.make_active {
            for meta in inner.projection_meta.values_mut() {
                if meta.name == commit.name {
                    meta.active = meta.version == commit.version;
                }
            }
        }
        let meta = inner.projection_meta.entry(key).or_insert(ProjectionMeta {
            name: commit.name.clone(),
            version: commit.version,
            active: commit.make_active,
            schema_hash: commit.schema_hash.clone(),
            storage: commit.storage.clone(),
            holder: Some(commit.holder.clone()),
            position: commit.new_position,
        });
        meta.position = commit.new_position;
        meta.schema_hash = commit.schema_hash.clone();
        meta.holder = Some(commit.holder.clone());
        meta.storage = commit.storage.clone();
        if commit.make_active {
            meta.active = true;
        }
        // The log notify already fired when the events were appended. This second wake is
        // how a live query learns the projection row moved. A missed one is still safe:
        // the next wake re-runs the query against the current rows.
        wake_changes(&inner);
        Ok(true)
    }

    async fn projection_row(
        &self,
        name: &str,
        version: u32,
        key: &str,
        _table: Option<&str>,
    ) -> Result<Option<Value>, StoreError> {
        Ok(self
            .lock()?
            .projection_rows
            .get(&(name.to_owned(), version, key.to_owned()))
            .cloned())
    }

    async fn projection_rows_page(
        &self,
        query: &ProjectionRowsQuery,
    ) -> Result<Vec<(String, Value)>, StoreError> {
        let rows = self
            .projection_rows(&query.name, query.version, query.table.as_deref())
            .await?;
        Ok(read::page_projection_rows(rows, query))
    }

    async fn projection_rows(
        &self,
        name: &str,
        version: u32,
        _table: Option<&str>,
    ) -> Result<Vec<(String, Value)>, StoreError> {
        let inner = self.lock()?;
        Ok(inner
            .projection_rows
            .iter()
            .filter(|((row_name, row_version, _), _)| row_name == name && *row_version == version)
            .map(|((_, _, key), value)| (key.clone(), value.clone()))
            .collect())
    }

    async fn projection_aside(
        &self,
        name: &str,
        version: u32,
    ) -> Result<Vec<AsideEvent>, StoreError> {
        Ok(self
            .lock()?
            .projection_aside
            .get(&(name.to_owned(), version))
            .cloned()
            .unwrap_or_default())
    }

    async fn projection_prepare_table(
        &self,
        table: &str,
        columns: &[ColumnDef],
        mode: crate::projection::TableMigrate,
    ) -> Result<PrepareOutcome, StoreError> {
        if table.starts_with("triad_") {
            return Err(StoreError::Backend(format!(
                "refusing projection table `{table}`: names starting with triad_ belong to the event store"
            )));
        }
        let mut inner = self.lock()?;
        match inner.projection_tables.get(table) {
            None => {
                inner
                    .projection_tables
                    .insert(table.to_owned(), columns.to_vec());
                Ok(PrepareOutcome::Created)
            }
            Some(have) if have == columns => Ok(PrepareOutcome::Unchanged),
            Some(have) => {
                let sql = crate::projection::migration_sql(table, have, columns);
                let drops = sql.iter().any(|line| line.contains("DROP COLUMN"));
                let allowed = match mode {
                    crate::projection::TableMigrate::Off => false,
                    crate::projection::TableMigrate::Extend => !drops,
                    crate::projection::TableMigrate::Destructive => true,
                };
                if !allowed {
                    return Ok(PrepareOutcome::Blocked { sql });
                }
                inner
                    .projection_tables
                    .insert(table.to_owned(), columns.to_vec());
                Ok(PrepareOutcome::Migrated { sql })
            }
        }
    }

    async fn projection_reset(
        &self,
        name: &str,
        version: u32,
        _table: Option<&str>,
        schema_hash: &str,
    ) -> Result<(), StoreError> {
        let mut inner = self.lock()?;
        inner
            .projection_rows
            .retain(|(row_name, row_version, _), _| !(row_name == name && *row_version == version));
        inner.projection_aside.remove(&(name.to_owned(), version));
        if let Some(meta) = inner.projection_meta.get_mut(&(name.to_owned(), version)) {
            meta.position = 0;
            meta.schema_hash = schema_hash.to_owned();
        }
        Ok(())
    }

    async fn complete_timer(&self, id: &str) -> Result<(), StoreError> {
        let mut inner = self.lock()?;
        if let Some(row) = inner.timers.iter_mut().find(|row| row.timer.id == id) {
            row.completed = true;
        }
        Ok(())
    }
}

fn idem_key(aggregate: &str, id: &str, key: &str) -> (String, String, String) {
    (aggregate.to_owned(), id.to_owned(), key.to_owned())
}

fn existing_idem(
    inner: &Inner,
    aggregate: &str,
    id: &str,
    write: &IdempotencyWrite,
) -> Result<Option<ApplyOutcome>, StoreError> {
    let Some(cached) = inner.idempotency.get(&idem_key(aggregate, id, &write.key)) else {
        return Ok(None);
    };
    if cached.fingerprint != write.fingerprint {
        return Err(StoreError::IdempotencyMismatch);
    }
    Ok(Some(ApplyOutcome::Replayed(cached.clone())))
}

fn remember_locked(
    inner: &mut Inner,
    aggregate: &str,
    id: &str,
    write: &IdempotencyWrite,
    version: u64,
) {
    inner.idempotency.insert(
        idem_key(aggregate, id, &write.key),
        CachedCommand {
            key: write.key.clone(),
            fingerprint: write.fingerprint.clone(),
            version,
            events: write.events.clone(),
            state: write.state.clone(),
        },
    );
}

fn append_locked(
    inner: &mut Inner,
    aggregate: &str,
    id: &str,
    expected_version: u64,
    events: &[EventWrite],
) -> Result<u64, StoreError> {
    let event_ids: Vec<String> = events.iter().map(|_| new_event_id()).collect();
    let (version, versions) = {
        let stream = inner.streams.entry(key(aggregate, id)).or_default();
        let current = u64::try_from(stream.len()).unwrap_or(u64::MAX);
        if current != expected_version {
            return Err(StoreError::Conflict {
                expected: expected_version,
            });
        }
        for (offset, (event, event_id)) in events.iter().zip(&event_ids).enumerate() {
            let version = current + u64::try_from(offset).unwrap_or(0) + 1;
            stream.push(EnrichedEvent {
                version,
                event_type: event.event_type.clone(),
                payload: event.payload.clone(),
                schema_version: event.schema_version,
                event_id: event_id.clone(),
                meta: event.meta.clone(),
            });
        }
        let version = u64::try_from(stream.len()).unwrap_or(u64::MAX);
        let versions: Vec<u64> = (current + 1..=version).collect();
        (version, versions)
    };
    push_recorded(inner, aggregate, id, &versions, events, &event_ids);
    Ok(version)
}

fn save_locked(
    inner: &mut Inner,
    aggregate: &str,
    id: &str,
    expected_version: u64,
    state: &Value,
    events: &[EventWrite],
) -> Result<u64, StoreError> {
    let current = inner
        .states
        .get(&key(aggregate, id))
        .map_or(0, |(version, _)| *version);
    if current != expected_version {
        return Err(StoreError::Conflict {
            expected: expected_version,
        });
    }
    let version = current + 1;
    inner
        .states
        .insert(key(aggregate, id), (version, state.clone()));
    let event_ids: Vec<String> = events.iter().map(|_| new_event_id()).collect();
    push_recorded(
        inner,
        aggregate,
        id,
        &vec![version; events.len()],
        events,
        &event_ids,
    );
    Ok(version)
}
