//! In-process store for tests and local runs. Not durable.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::Value;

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
    /// Woken with the newest log position after every write that adds log records.
    changes: tokio::sync::watch::Sender<u64>,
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
}

fn key(aggregate: &str, id: &str) -> Key {
    (aggregate.to_owned(), id.to_owned())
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
        });
    }
    if !events.is_empty() {
        let head = u64::try_from(inner.log.len()).unwrap_or(u64::MAX);
        inner.changes.send_replace(head);
    }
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
