//! Outbox rows carry one version per event (event-sourced) and stable ids.

use serde_json::json;
use triad_runtime::{MemoryStore, NewEvent, Store};

fn event(n: u64) -> NewEvent {
    NewEvent {
        event_type: "Deposited".into(),
        payload: json!({ "Deposited": { "amount_cents": n } }),
    }
}

#[tokio::test]
async fn each_event_of_a_multi_event_append_gets_its_own_version() {
    let store = MemoryStore::new();
    store
        .append_events("Account", "a", 0, &[event(1)])
        .await
        .unwrap();
    store
        .append_events("Account", "a", 1, &[event(2), event(3)])
        .await
        .unwrap();
    let pending = store.pending_outbox(10).await.unwrap();
    let versions: Vec<u64> = pending.iter().map(|m| m.version).collect();
    assert_eq!(versions, [1, 2, 3]);
    let mut ids: Vec<i64> = pending.iter().map(|m| m.id).collect();
    ids.dedup();
    assert_eq!(ids.len(), 3, "outbox ids are unique");
}

#[tokio::test]
async fn state_stored_events_share_the_saved_row_version() {
    let store = MemoryStore::new();
    store
        .save_state("Ledger", "l", 0, &json!({}), &[event(1), event(2)])
        .await
        .unwrap();
    let versions: Vec<u64> = store
        .pending_outbox(10)
        .await
        .unwrap()
        .iter()
        .map(|m| m.version)
        .collect();
    assert_eq!(versions, [1, 1]);
}
