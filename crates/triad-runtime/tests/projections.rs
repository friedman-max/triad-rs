//! Declared projections on MemoryStore: catch-up, set-aside, the lock, inline rows, and wake-ups.

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;
use triad_core::{App, Lifecycle, Projection, ProjectionScenario, RecordedEvent};
use triad_runtime::{MemoryStore, ProjectionRunner, Runtime, Store};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
struct Count {
    n: i64,
}

impl Projection for Count {
    const NAME: &'static str = "Count";
    fn reads() -> &'static [&'static str] {
        &["Item.Added", "Item.Boom"]
    }
    fn key(record: &RecordedEvent) -> Option<String> {
        Some(record.stream_id.clone())
    }
    fn apply(row: Option<Self>, record: &RecordedEvent) -> Result<Option<Self>, String> {
        if record.event_type == "Boom" {
            return Err("boom".into());
        }
        let mut row = row.unwrap_or(Self { n: 0 });
        row.n += 1;
        Ok(Some(row))
    }
    fn scenarios() -> Vec<ProjectionScenario<Self>> {
        vec![
            ProjectionScenario::new("one")
                .given("Item", "a", json!({ "Added": {} }))
                .then_row("a", Self { n: 1 }),
        ]
    }
}

fn app() -> App {
    App::new("counts").projection::<Count>(Lifecycle::Background)
}

fn added(stream: &str) -> triad_runtime::NewEvent {
    let _ = stream;
    triad_runtime::NewEvent {
        event_type: "Added".into(),
        payload: json!({ "Added": {} }),
    }
}

#[tokio::test]
async fn background_projection_folds_and_checkpoints_once() {
    let store = Arc::new(MemoryStore::new());
    store
        .append_events("Item", "a", 0, &[added("a"), added("a")])
        .await
        .unwrap();
    let runner = ProjectionRunner::new(&app(), store).batch_size(1);
    let first = runner.step("Count").await.unwrap();
    assert!(first.leader);
    assert_eq!(first.applied, 1);
    let rest = runner.catch_up().await.unwrap();
    assert_eq!(rest[0].position, 2);
    assert_eq!(rest[0].lag, 0);
    let rows = runner.rows("Count").await.unwrap();
    assert_eq!(rows, vec![("a".into(), json!({ "n": 2 }))]);
    let again = runner.catch_up().await.unwrap();
    assert_eq!(again[0].applied, 0);
}

#[tokio::test]
async fn a_failing_event_is_set_aside_and_other_streams_continue() {
    let store = Arc::new(MemoryStore::new());
    store
        .append_events("Item", "bad", 0, &[added("bad")])
        .await
        .unwrap();
    store
        .append_events(
            "Item",
            "bad",
            1,
            &[triad_runtime::NewEvent {
                event_type: "Boom".into(),
                payload: json!({ "Boom": {} }),
            }],
        )
        .await
        .unwrap();
    store
        .append_events("Item", "bad", 2, &[added("bad")])
        .await
        .unwrap();
    store
        .append_events("Item", "good", 0, &[added("good")])
        .await
        .unwrap();
    let runner = ProjectionRunner::new(&app(), store);
    runner.catch_up().await.unwrap();
    let rows = runner.rows("Count").await.unwrap();
    let good = rows.iter().find(|(key, _)| key == "good").unwrap();
    assert_eq!(good.1["n"], 1);
    let bad = rows.iter().find(|(key, _)| key == "bad").unwrap();
    assert_eq!(bad.1["n"], 1, "the event after the failure is not folded");
    let aside = runner.list_set_aside("Count").await.unwrap();
    assert!(aside.iter().any(|event| event.event_type == "Boom"));
    assert!(
        aside
            .iter()
            .any(|event| event.status == triad_runtime::AsideStatus::Queued)
    );
    let boom = aside
        .iter()
        .find(|event| event.event_type == "Boom")
        .unwrap();
    runner.drop_set_aside("Count", boom.position).await.unwrap();
    let rows = runner.rows("Count").await.unwrap();
    let bad = rows.iter().find(|(key, _)| key == "bad").unwrap();
    assert_eq!(bad.1["n"], 2, "dropping the failure folds the queued event");
}

#[tokio::test]
async fn one_runner_holds_the_lock_until_it_releases_it() {
    let store = Arc::new(MemoryStore::new());
    let first = ProjectionRunner::new(&app(), Arc::clone(&store)).holder("one");
    let second = ProjectionRunner::new(&app(), store).holder("two");
    assert!(first.acquire("Count").await.unwrap());
    assert!(!second.acquire("Count").await.unwrap());
    let skipped = second.catch_up().await.unwrap();
    assert!(!skipped[0].leader);
    first.release("Count").await.unwrap();
    assert!(second.acquire("Count").await.unwrap());
}

#[tokio::test]
async fn the_runner_wakes_when_the_log_changes() {
    let store = Arc::new(MemoryStore::new());
    let runner =
        ProjectionRunner::new(&app(), Arc::clone(&store)).poll_interval(Duration::from_secs(30));
    let (send, recv) = tokio::sync::oneshot::channel();
    let handle = tokio::spawn(async move {
        runner
            .run(Box::pin(async move {
                let _ = recv.await;
            }))
            .await
            .unwrap();
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    store
        .append_events("Item", "a", 0, &[added("a")])
        .await
        .unwrap();
    let rows = wait_for_row(&store).await;
    assert_eq!(rows[0].1["n"], 1);
    let _ = send.send(());
    handle.await.unwrap();
}

async fn wait_for_row(store: &Arc<MemoryStore>) -> Vec<(String, serde_json::Value)> {
    for _ in 0..50 {
        let rows = store.projection_rows("Count", 1, None).await.unwrap();
        if !rows.is_empty() {
            return rows;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("projection did not wake");
}

#[tokio::test]
async fn inline_is_refused_and_a_command_still_commits_once() {
    let app = App::new("bank")
        .aggregate::<bank::Account>(triad_core::Persistence::EventSourced)
        .projection::<bank::AccountBalance>(Lifecycle::Inline);
    let message = app.registration_errors().join(" ");
    assert!(
        message.contains("not supported yet"),
        "inline must be rejected at registration, got {message}"
    );
    let runtime = Runtime::new(&app, MemoryStore::new());
    let id = "acc-1".to_owned();
    runtime
        .execute::<bank::Account>(
            &id,
            &bank::AccountCommand::Open {
                owner: "ada".into(),
                overdraft_limit_cents: 0,
            },
            &triad_core::Ctx::new(1),
        )
        .await
        .unwrap();
    let rows = runtime
        .store()
        .projection_rows("AccountBalance", 1, None)
        .await
        .unwrap();
    assert!(
        rows.is_empty(),
        "a refused inline projection must not fold after the command commits"
    );
}

#[tokio::test]
async fn dropping_the_last_failed_event_keeps_the_existing_row() {
    let store = Arc::new(MemoryStore::new());
    store
        .append_events("Item", "kept", 0, &[added("kept")])
        .await
        .unwrap();
    store
        .append_events(
            "Item",
            "kept",
            1,
            &[triad_runtime::NewEvent {
                event_type: "Boom".into(),
                payload: json!({ "Boom": {} }),
            }],
        )
        .await
        .unwrap();
    let runner = ProjectionRunner::new(&app(), Arc::clone(&store));
    runner.catch_up().await.unwrap();
    let aside = runner.list_set_aside("Count").await.unwrap();
    let boom = aside
        .iter()
        .find(|event| event.event_type == "Boom")
        .unwrap();
    runner.drop_set_aside("Count", boom.position).await.unwrap();
    let rows = runner.rows("Count").await.unwrap();
    let kept = rows.iter().find(|(key, _)| key == "kept").unwrap();
    assert_eq!(
        kept.1["n"], 1,
        "dropping the last event must not delete the row"
    );
}

fn count_query() -> triad_core::QueryDecl {
    triad_core::QueryDecl::new("CountOf")
        .param("id")
        .by_key("id")
        .select::<Count, serde_json::Value, _>(|rows, params| {
            let id = params
                .get("id")
                .and_then(|value| value.as_str())
                .unwrap_or("");
            let seen = rows.len();
            rows.get(id)
                .map(|row| json!({ "n": row.n, "seen": seen }))
                .ok_or(triad_core::QueryError::NotFound)
        })
}

#[tokio::test]
async fn a_keyed_query_does_not_load_every_row() {
    let app = App::new("counts")
        .projection::<Count>(Lifecycle::Background)
        .query(count_query());
    let store = Arc::new(MemoryStore::new());
    store
        .append_events("Item", "a", 0, &[added("a")])
        .await
        .unwrap();
    store
        .append_events("Item", "b", 0, &[added("b")])
        .await
        .unwrap();
    let runner = ProjectionRunner::new(&app, store);
    runner.catch_up().await.unwrap();
    let row = runner
        .query("CountOf", &json!({ "id": "a" }))
        .await
        .unwrap();
    assert_eq!(row["n"], 1);
    assert_eq!(row["seen"], 1, "the select was handed every row");
}

#[tokio::test]
async fn an_on_request_fold_failure_is_returned() {
    let app = App::new("counts")
        .projection::<Count>(Lifecycle::OnRequest)
        .query(count_query());
    let store = Arc::new(MemoryStore::new());
    store
        .append_events(
            "Item",
            "a",
            0,
            &[triad_runtime::NewEvent {
                event_type: "Boom".into(),
                payload: json!({ "Boom": {} }),
            }],
        )
        .await
        .unwrap();
    let runner = ProjectionRunner::new(&app, store);
    let error = runner
        .query("CountOf", &json!({ "id": "a" }))
        .await
        .unwrap_err();
    let text = error.to_string();
    assert!(text.contains("boom"), "{text}");
}
