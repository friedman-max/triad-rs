//! The opt-in state cache: a cached state is brought up to date with only the newer events,
//! and stays correct when another process writes to the same store.

use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bank::{Account, AccountCommand};
use triad_core::Ctx;
use triad_runtime::{EnrichedEvent, MemoryStore, Runtime, Store, StoreError};

fn deposit(cents: u64) -> AccountCommand {
    AccountCommand::Deposit {
        amount_cents: NonZeroU64::new(cents).unwrap(),
    }
}

fn open() -> AccountCommand {
    AccountCommand::Open {
        owner: "alice".into(),
        overdraft_limit_cents: 0,
    }
}

#[tokio::test]
async fn cached_runtime_sees_writes_from_another_runtime() {
    let store = Arc::new(MemoryStore::new());
    let cached = Runtime::new(&bank::app(), Arc::clone(&store)).with_state_cache(16);
    let other = Runtime::new(&bank::app(), Arc::clone(&store));
    let id = "acc".to_owned();
    let ctx = Ctx::default();
    cached.execute::<Account>(&id, &open(), &ctx).await.unwrap();
    cached
        .execute::<Account>(&id, &deposit(100), &ctx)
        .await
        .unwrap();
    // Another process appends behind the cache's back.
    other
        .execute::<Account>(&id, &deposit(50), &ctx)
        .await
        .unwrap();
    let loaded = cached.load::<Account>(&id).await.unwrap();
    assert_eq!(loaded.version, 3);
    assert_eq!(loaded.state.balance_cents, 150);
    // A write based on the cache still lands at the right version.
    let done = cached
        .execute::<Account>(&id, &deposit(1), &ctx)
        .await
        .unwrap();
    assert_eq!(done.version, 4);
    assert_eq!(done.state.balance_cents, 151);
}

/// Counts how the runtime reads streams, to prove the cache reads only the tail.
struct Counting {
    inner: MemoryStore,
    full_loads: AtomicU64,
    events_read: AtomicU64,
}

impl Store for Counting {
    async fn load_events(
        &self,
        aggregate: &str,
        id: &str,
    ) -> Result<Vec<triad_runtime::StoredEvent>, StoreError> {
        self.inner.load_events(aggregate, id).await
    }
    async fn append_events(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        events: &[triad_runtime::NewEvent],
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
        events: &[triad_runtime::EventWrite],
    ) -> Result<u64, StoreError> {
        self.inner
            .append_writes(aggregate, id, expected_version, events)
            .await
    }
    async fn load_state(
        &self,
        aggregate: &str,
        id: &str,
    ) -> Result<Option<(u64, serde_json::Value)>, StoreError> {
        self.inner.load_state(aggregate, id).await
    }
    async fn save_state(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        state: &serde_json::Value,
        events: &[triad_runtime::NewEvent],
    ) -> Result<u64, StoreError> {
        self.inner
            .save_state(aggregate, id, expected_version, state, events)
            .await
    }
    async fn pending_outbox(
        &self,
        limit: u32,
    ) -> Result<Vec<triad_runtime::OutboxMessage>, StoreError> {
        self.inner.pending_outbox(limit).await
    }
    async fn mark_published(&self, ids: &[i64]) -> Result<(), StoreError> {
        self.inner.mark_published(ids).await
    }
    async fn load_enriched(
        &self,
        aggregate: &str,
        id: &str,
    ) -> Result<Vec<EnrichedEvent>, StoreError> {
        self.full_loads.fetch_add(1, Ordering::SeqCst);
        let events = self.inner.load_enriched(aggregate, id).await?;
        self.events_read
            .fetch_add(events.len() as u64, Ordering::SeqCst);
        Ok(events)
    }
    async fn load_enriched_after(
        &self,
        aggregate: &str,
        id: &str,
        after_version: u64,
    ) -> Result<Vec<EnrichedEvent>, StoreError> {
        let events = self
            .inner
            .load_enriched_after(aggregate, id, after_version)
            .await?;
        self.events_read
            .fetch_add(events.len() as u64, Ordering::SeqCst);
        Ok(events)
    }
}

#[tokio::test]
async fn a_warm_cache_reads_only_new_events() {
    let store = Counting {
        inner: MemoryStore::new(),
        full_loads: AtomicU64::new(0),
        events_read: AtomicU64::new(0),
    };
    let rt = Runtime::new(&bank::app(), store).with_state_cache(16);
    let id = "acc".to_owned();
    let ctx = Ctx::default();
    rt.execute::<Account>(&id, &open(), &ctx).await.unwrap();
    for _ in 0..50 {
        rt.execute::<Account>(&id, &deposit(1), &ctx).await.unwrap();
    }
    // One full load (the very first, of an empty stream); every later command reads only the
    // events after its cached version, which is none because the cache is updated on write.
    assert_eq!(rt.store().full_loads.load(Ordering::SeqCst), 1);
    assert_eq!(rt.store().events_read.load(Ordering::SeqCst), 0);
    assert_eq!(
        rt.load::<Account>(&id).await.unwrap().state.balance_cents,
        50
    );
}
