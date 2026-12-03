//! In-process store for tests and local runs. Not durable.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::Value;

use crate::store::{
    EnrichedEvent, EventWrite, LogRecord, NewEvent, OutboxMessage, Store, StoreError, StoredEvent,
    new_event_id,
};

type Key = (String, String);

#[derive(Default)]
struct Inner {
    streams: HashMap<Key, Vec<EnrichedEvent>>,
    states: HashMap<Key, (u64, Value)>,
    outbox: Vec<(OutboxMessage, bool)>,
    log: Vec<LogRecord>,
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
}

impl Store for MemoryStore {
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
}
