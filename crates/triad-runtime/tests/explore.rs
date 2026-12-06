//! Stream lists and filtered log reads on the in-memory store.

use serde_json::json;
use triad_runtime::{LogFilter, MemoryStore, NewEvent, Store, StreamQuery};

fn event(name: &str) -> NewEvent {
    NewEvent {
        event_type: name.into(),
        payload: json!({ name: { "note": name } }),
    }
}

#[tokio::test]
async fn lists_streams_without_typing_and_filters_the_log() {
    let store = MemoryStore::new();
    store
        .append_events("Account", "a1", 0, &[event("Opened"), event("Deposited")])
        .await
        .unwrap();
    store
        .append_events("Account", "b1", 0, &[event("Opened")])
        .await
        .unwrap();
    store
        .save_state("Ledger", "l1", 0, &json!({ "ok": true }), &[])
        .await
        .unwrap();

    let page = store
        .list_streams(&StreamQuery::new("Account"))
        .await
        .unwrap();
    assert_eq!(
        page.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
        ["a1", "b1"]
    );
    assert_eq!(page[0].version, 2);
    assert_eq!(store.stream_version("Account", "a1").await.unwrap(), 2);
    assert_eq!(
        store.stream_version("Account", "a").await.unwrap(),
        0,
        "a substring of a stream id is not that stream"
    );
    assert_eq!(store.stream_version("Ledger", "l1").await.unwrap(), 1);
    assert_eq!(page[0].last_event.as_deref(), Some("Deposited"));
    assert!(page[0].updated_at_ms > 0);
    assert!(page[0].position > 0);

    let mut search = StreamQuery::new("Account");
    search.search = "b".into();
    let found = store.list_streams(&search).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, "b1");

    let mut after = StreamQuery::new("Account");
    after.after_id = "a1".into();
    after.limit = 10;
    let next = store.list_streams(&after).await.unwrap();
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].id, "b1");

    let state_only = store
        .list_streams(&StreamQuery::new("Ledger"))
        .await
        .unwrap();
    assert_eq!(state_only.len(), 1);
    assert_eq!(state_only[0].id, "l1");
    assert_eq!(state_only[0].version, 1);
    assert!(state_only[0].last_event.is_none());

    let deposited = store
        .read_filtered(&LogFilter {
            event_type: Some("Deposited".into()),
            search: Some("deposit".into()),
            limit: 10,
            ..LogFilter::default()
        })
        .await
        .unwrap();
    assert_eq!(deposited.len(), 1);
    assert_eq!(deposited[0].stream_id, "a1");
    assert!(deposited[0].recorded_at_ms > 0);

    let chart = store.log_histogram(&LogFilter::default(), 4).await.unwrap();
    assert_eq!(
        chart.buckets.iter().map(|bucket| bucket.count).sum::<u64>(),
        3
    );
    assert!(!chart.truncated);

    let rows = store
        .projection_rows_page(&triad_runtime::ProjectionRowsQuery {
            name: "Missing".into(),
            version: 1,
            table: None,
            search: String::new(),
            after_key: String::new(),
            limit: 10,
        })
        .await
        .unwrap();
    assert!(rows.is_empty());
}
