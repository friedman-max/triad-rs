//! In-process store for tests and local runs. Not durable.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::Value;

use crate::store::{NewEvent, OutboxMessage, Store, StoreError, StoredEvent};

type Key = (String, String);

#[derive(Default)]
struct Inner {
    streams: HashMap<Key, Vec<StoredEvent>>,
    states: HashMap<Key, (u64, Value)>,
    outbox: Vec<(OutboxMessage, bool)>,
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

/// Adds one outbox row per event; `versions[i]` is the version recorded for `events[i]`.
fn push_outbox(
    inner: &mut Inner,
    aggregate: &str,
    id: &str,
    versions: &[u64],
    events: &[NewEvent],
) {
    for (event, &version) in events.iter().zip(versions) {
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
    }
}

impl Store for MemoryStore {
    async fn load_events(&self, aggregate: &str, id: &str) -> Result<Vec<StoredEvent>, StoreError> {
        Ok(self
            .lock()?
            .streams
            .get(&key(aggregate, id))
            .cloned()
            .unwrap_or_default())
    }

    async fn append_events(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        events: &[NewEvent],
    ) -> Result<u64, StoreError> {
        let mut inner = self.lock()?;
        let stream = inner.streams.entry(key(aggregate, id)).or_default();
        let current = stream.len() as u64;
        if current != expected_version {
            return Err(StoreError::Conflict {
                expected: expected_version,
            });
        }
        for (offset, event) in events.iter().enumerate() {
            stream.push(StoredEvent {
                version: current + offset as u64 + 1,
                event_type: event.event_type.clone(),
                payload: event.payload.clone(),
            });
        }
        let version = stream.len() as u64;
        let versions: Vec<u64> = (current + 1..=version).collect();
        push_outbox(&mut inner, aggregate, id, &versions, events);
        Ok(version)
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
        let mut inner = self.lock()?;
        let current = inner.states.get(&key(aggregate, id)).map_or(0, |(v, _)| *v);
        if current != expected_version {
            return Err(StoreError::Conflict {
                expected: expected_version,
            });
        }
        let version = current + 1;
        inner
            .states
            .insert(key(aggregate, id), (version, state.clone()));
        push_outbox(
            &mut inner,
            aggregate,
            id,
            &vec![version; events.len()],
            events,
        );
        Ok(version)
    }

    async fn pending_outbox(&self, limit: u32) -> Result<Vec<OutboxMessage>, StoreError> {
        Ok(self
            .lock()?
            .outbox
            .iter()
            .filter(|(_, published)| !published)
            .take(limit as usize)
            .map(|(m, _)| m.clone())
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
}
