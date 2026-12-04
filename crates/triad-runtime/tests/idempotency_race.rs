//! The second of two same-key commands can observe the first command's commit
//! between its idempotency lookup and its load. It must replay the stored result,
//! not return the domain error for the new state.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use bank::{Account, AccountCommand};
use triad_core::Ctx;
use triad_runtime::{
    ApplyOutcome, EventWrite, ExecuteOptions, IdempotencyWrite, MemoryStore, NewEvent,
    OutboxMessage, Runtime, Store, StoreError, StoredEvent,
};

/// Holds the first `lookup_idempotency` until the other command has committed.
struct HoldFirstLookup {
    inner: MemoryStore,
    lookups: AtomicU32,
    armed: AtomicBool,
    release: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
}

impl HoldFirstLookup {
    fn new() -> Self {
        Self {
            inner: MemoryStore::new(),
            lookups: AtomicU32::new(0),
            armed: AtomicBool::new(false),
            release: Mutex::new(None),
        }
    }
}

impl Store for HoldFirstLookup {
    async fn load_events(&self, aggregate: &str, id: &str) -> Result<Vec<StoredEvent>, StoreError> {
        self.inner.load_events(aggregate, id).await
    }

    async fn append_events(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        events: &[NewEvent],
    ) -> Result<u64, StoreError> {
        self.inner
            .append_events(aggregate, id, expected_version, events)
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
        events: &[NewEvent],
    ) -> Result<u64, StoreError> {
        self.inner
            .save_state(aggregate, id, expected_version, state, events)
            .await
    }

    async fn pending_outbox(&self, limit: u32) -> Result<Vec<OutboxMessage>, StoreError> {
        self.inner.pending_outbox(limit).await
    }

    async fn mark_published(&self, ids: &[i64]) -> Result<(), StoreError> {
        self.inner.mark_published(ids).await
    }

    async fn lookup_idempotency(
        &self,
        aggregate: &str,
        id: &str,
        key: &str,
    ) -> Result<Option<triad_runtime::CachedCommand>, StoreError> {
        let n = self.lookups.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            let (tx, rx) = tokio::sync::oneshot::channel();
            *self.release.lock().expect("release") = Some(tx);
            self.armed.store(true, Ordering::Release);
            let _ = rx.await;
        } else {
            while !self.armed.load(Ordering::Acquire) {
                tokio::task::yield_now().await;
            }
        }
        // Both lookups ran before either commit, so this result is a miss. The caller
        // that was held then loads a stream the other command has already opened.
        self.inner.lookup_idempotency(aggregate, id, key).await
    }

    async fn append_idempotent(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        events: &[EventWrite],
        idempotency: &IdempotencyWrite,
    ) -> Result<ApplyOutcome, StoreError> {
        let outcome = self
            .inner
            .append_idempotent(aggregate, id, expected_version, events, idempotency)
            .await?;
        if let Some(tx) = self.release.lock().expect("release").take() {
            let _ = tx.send(());
        }
        Ok(outcome)
    }
}

#[tokio::test]
async fn a_same_key_command_that_loads_after_the_commit_replays() {
    let runtime = Runtime::new(&bank::app(), HoldFirstLookup::new());
    let open = AccountCommand::Open {
        owner: "ada".into(),
        overdraft_limit_cents: 0,
    };
    let options = ExecuteOptions::idempotent("open-once");
    let id = "a".to_owned();
    let first = Ctx::new(0);
    let second = Ctx::new(1);
    let (left, right) = tokio::join!(
        runtime.execute_with::<Account>(&id, &open, &first, options.clone()),
        runtime.execute_with::<Account>(&id, &open, &second, options),
    );
    let left = left.expect("first command");
    let right = right.expect("second command replays instead of account.already_open");
    assert_eq!(left.version, 1);
    assert_eq!(right.version, 1);
    assert_eq!(
        runtime
            .load::<Account>(&"a".to_owned())
            .await
            .unwrap()
            .version,
        1
    );
}
