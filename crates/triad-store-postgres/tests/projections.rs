//! Declared projections against PostgreSQL. Skipped unless `TRIAD_TEST_DATABASE_URL` is set.
//!
//! ```sh
//! TRIAD_TEST_DATABASE_URL=postgres://triad@localhost:5432/triad cargo test -p triad-store-postgres --test projections
//! ```

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

/// These tests share projection names, so they take one lock.
static GATE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

use serde::{Deserialize, Serialize};
use serde_json::json;
use triad_core::{
    App, Lifecycle, Projection, ProjectionScenario, ProjectionStorage, RecordedEvent,
};
use triad_runtime::{
    AsideStatus, NewEvent, ProjectionCommit, ProjectionError, ProjectionRunner, Store,
};
use triad_store_postgres::{PostgresStore, projection_commit_rolls_back};

async fn store() -> Option<PostgresStore> {
    let Ok(url) = std::env::var("TRIAD_TEST_DATABASE_URL") else {
        eprintln!("skipped: set TRIAD_TEST_DATABASE_URL to run Postgres projection tests");
        return None;
    };
    let store = PostgresStore::connect(&url).await.expect("connect");
    store.migrate().await.expect("migrate");
    // Tables created before the ownership comment still belong to these tests.
    for table in ["pg_count_rows", "pg_shape", "pg_shape_v2"] {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM information_schema.tables \
             WHERE table_schema = current_schema() AND table_name = $1)",
        )
        .bind(table)
        .fetch_one(store.pool())
        .await
        .expect("table lookup");
        if exists {
            sqlx::query(&format!(
                "COMMENT ON TABLE \"{table}\" IS 'triad-projection'"
            ))
            .execute(store.pool())
            .await
            .expect("mark test table");
        }
    }
    Some(store)
}

fn unique(prefix: &str) -> String {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!(
        "{prefix}_{nanos}_{}",
        COUNTER.fetch_add(1, Ordering::SeqCst)
    )
}

fn added() -> NewEvent {
    NewEvent {
        event_type: "Added".into(),
        payload: json!({ "Added": {} }),
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
struct Count {
    n: i64,
}

impl Projection for Count {
    const NAME: &'static str = "PgCount";
    fn reads() -> &'static [&'static str] {
        &["Item.Added", "Item.Boom"]
    }
    fn storage() -> ProjectionStorage {
        ProjectionStorage::Table {
            name: "pg_count_rows",
        }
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
        Vec::new()
    }
}

fn count_app() -> App {
    App::new("pg").projection::<Count>(Lifecycle::Background)
}

#[tokio::test]
async fn a_crash_before_commit_does_not_apply_the_event_twice() {
    let _gate = GATE.lock().await;
    let Some(store) = store().await else { return };
    let name = unique("crash");
    let commit = |position| ProjectionCommit {
        name: name.clone(),
        version: 1,
        expected_position: position,
        new_position: position + 1,
        holder: "test".into(),
        storage: "document".into(),
        schema_hash: "h".into(),
        make_active: true,
        rows: vec![("a".into(), Some(json!({ "n": position + 1 })))],
        table: None,
        columns: Vec::new(),
        aside: Vec::new(),
        clear_aside: Vec::new(),
    };
    projection_commit_rolls_back(&store, &commit(0))
        .await
        .unwrap();
    let gone = store.projection_row(&name, 1, "a", None).await.unwrap();
    assert!(gone.is_none(), "a rolled-back batch leaves no row");
    assert!(store.projection_commit(&commit(0)).await.unwrap());
    let once = store.projection_row(&name, 1, "a", None).await.unwrap();
    assert_eq!(once.unwrap()["n"], 1);
    assert!(
        !store.projection_commit(&commit(0)).await.unwrap(),
        "a retry that still expects the old checkpoint writes nothing"
    );
    let still = store.projection_row(&name, 1, "a", None).await.unwrap();
    assert_eq!(still.unwrap()["n"], 1);
}

#[tokio::test]
async fn two_runners_take_turns_on_one_projection() {
    let _gate = GATE.lock().await;
    let Some(store) = store().await else { return };
    // Isolate the lock from other tests by using the real projection name; run serially enough
    // that we release before returning.
    let first = ProjectionRunner::new(&count_app(), store.clone()).holder("one");
    let second = ProjectionRunner::new(&count_app(), store.clone()).holder("two");
    assert!(first.acquire("PgCount").await.unwrap());
    assert!(!second.acquire("PgCount").await.unwrap());
    first.release("PgCount").await.unwrap();
    assert!(second.acquire("PgCount").await.unwrap());
    second.release("PgCount").await.unwrap();
}

#[tokio::test]
async fn a_failing_event_is_set_aside_and_another_stream_continues() {
    let _gate = GATE.lock().await;
    let Some(store) = store().await else { return };
    let bad = unique("bad");
    let good = unique("good");
    store
        .append_events("Item", &bad, 0, &[added()])
        .await
        .unwrap();
    store
        .append_events(
            "Item",
            &bad,
            1,
            &[NewEvent {
                event_type: "Boom".into(),
                payload: json!({ "Boom": {} }),
            }],
        )
        .await
        .unwrap();
    store
        .append_events("Item", &bad, 2, &[added()])
        .await
        .unwrap();
    store
        .append_events("Item", &good, 0, &[added()])
        .await
        .unwrap();
    // The shared table projection name is global, so give this run its own app name via a
    // document projection defined below. PgCount uses one table for every test, which is fine
    // as long as keys differ.
    let runner = ProjectionRunner::new(&count_app(), store.clone());
    runner.catch_up().await.unwrap();
    let rows = runner.rows("PgCount").await.unwrap();
    let good_row = rows.iter().find(|(key, _)| key == &good).unwrap();
    assert_eq!(good_row.1["n"], 1);
    let bad_row = rows.iter().find(|(key, _)| key == &bad).unwrap();
    assert_eq!(bad_row.1["n"], 1);
    let aside = runner.list_set_aside("PgCount").await.unwrap();
    let boom = aside
        .iter()
        .find(|event| event.stream_id == bad && event.event_type == "Boom")
        .unwrap();
    assert_eq!(boom.status, AsideStatus::Failed);
    runner
        .drop_set_aside("PgCount", boom.position)
        .await
        .unwrap();
    let rows = runner.rows("PgCount").await.unwrap();
    let bad_row = rows.iter().find(|(key, _)| key == &bad).unwrap();
    assert_eq!(bad_row.1["n"], 2);
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
struct ShapeV1 {
    label: String,
    n: i64,
}

impl Projection for ShapeV1 {
    const NAME: &'static str = "PgShape";
    const VERSION: u32 = 1;
    fn reads() -> &'static [&'static str] {
        &["Item.Added"]
    }
    fn storage() -> ProjectionStorage {
        ProjectionStorage::Table { name: "pg_shape" }
    }
    fn key(record: &RecordedEvent) -> Option<String> {
        Some(record.stream_id.clone())
    }
    fn apply(row: Option<Self>, _record: &RecordedEvent) -> Result<Option<Self>, String> {
        let mut row = row.unwrap_or(Self {
            label: "old".into(),
            n: 0,
        });
        row.n += 1;
        Ok(Some(row))
    }
    fn scenarios() -> Vec<ProjectionScenario<Self>> {
        Vec::new()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
struct ShapeV2 {
    title: String,
    n: String,
    flag: bool,
}

impl Projection for ShapeV2 {
    const NAME: &'static str = "PgShape";
    const VERSION: u32 = 2;
    fn reads() -> &'static [&'static str] {
        &["Item.Added"]
    }
    fn storage() -> ProjectionStorage {
        ProjectionStorage::Table { name: "pg_shape" }
    }
    fn key(record: &RecordedEvent) -> Option<String> {
        Some(record.stream_id.clone())
    }
    fn apply(row: Option<Self>, _record: &RecordedEvent) -> Result<Option<Self>, String> {
        let mut row = row.unwrap_or(Self {
            title: "new".into(),
            n: "0".into(),
            flag: true,
        });
        row.n = format!("{}+", row.n);
        Ok(Some(row))
    }
    fn scenarios() -> Vec<ProjectionScenario<Self>> {
        Vec::new()
    }
}

#[tokio::test]
async fn way1_adds_drops_retypes_and_recreates_a_column_postgres_cannot_cast() {
    let _gate = GATE.lock().await;
    let Some(store) = store().await else { return };
    let table = unique("cols");
    let old = vec![
        triad_core::ColumnDef {
            name: "label".into(),
            sql_type: "text".into(),
            nullable: true,
        },
        triad_core::ColumnDef {
            name: "n".into(),
            sql_type: "bigint".into(),
            nullable: true,
        },
        triad_core::ColumnDef {
            name: "flag".into(),
            sql_type: "boolean".into(),
            nullable: true,
        },
    ];
    let created = store
        .projection_prepare_table(&table, &old, triad_runtime::TableMigrate::Destructive)
        .await
        .unwrap();
    assert!(matches!(created, triad_runtime::PrepareOutcome::Created));
    sqlx::query(&format!(
        "INSERT INTO {table} (triad_key, triad_position, label, n, flag) VALUES ('a', 1, 'hi', 3, true)"
    ))
    .execute(store.pool())
    .await
    .unwrap();
    let want = vec![
        triad_core::ColumnDef {
            name: "title".into(),
            sql_type: "text".into(),
            nullable: true,
        },
        triad_core::ColumnDef {
            name: "n".into(),
            sql_type: "text".into(),
            nullable: true,
        },
        triad_core::ColumnDef {
            name: "flag".into(),
            sql_type: "bigint".into(),
            nullable: true,
        },
    ];
    let migrated = store
        .projection_prepare_table(&table, &want, triad_runtime::TableMigrate::Destructive)
        .await
        .unwrap();
    let triad_runtime::PrepareOutcome::Migrated { sql } = migrated else {
        panic!("expected a migration, got {migrated:?}");
    };
    let joined = sql.join("\n");
    assert!(joined.contains("DROP COLUMN label"), "{joined}");
    assert!(joined.contains("ADD COLUMN title"), "{joined}");
    assert!(joined.contains("ALTER COLUMN n TYPE text"), "{joined}");
    let columns: Vec<(String, String)> = sqlx::query_as(
        "SELECT column_name, udt_name FROM information_schema.columns \
         WHERE table_name = $1 AND column_name IN ('label', 'title', 'n', 'flag')",
    )
    .bind(&table)
    .fetch_all(store.pool())
    .await
    .unwrap();
    let mut found: Vec<_> = columns.into_iter().collect();
    found.sort();
    assert!(found.iter().all(|(name, _)| name != "label"));
    assert!(
        found
            .iter()
            .any(|(name, udt)| name == "title" && udt == "text")
    );
    assert!(found.iter().any(|(name, udt)| name == "n" && udt == "text"));
    assert!(
        found
            .iter()
            .any(|(name, udt)| name == "flag" && udt == "int8"),
        "a boolean column that cannot become bigint is dropped and added: {found:?}"
    );
    let flag: Option<i64> =
        sqlx::query_scalar(&format!("SELECT flag FROM {table} WHERE triad_key = 'a'"))
            .fetch_one(store.pool())
            .await
            .unwrap();
    assert!(flag.is_none(), "the recreated column is empty until replay");
}

#[tokio::test]
async fn way1_off_refuses_to_start_and_shows_the_sql() {
    let _gate = GATE.lock().await;
    let Some(store) = store().await else { return };
    reset_shape(&store).await;
    let id = unique("shape");
    store
        .append_events("Item", &id, 0, &[added()])
        .await
        .unwrap();
    let v1 = ProjectionRunner::new(
        &App::new("pg").projection::<ShapeV1>(Lifecycle::Background),
        store.clone(),
    );
    v1.catch_up().await.unwrap();
    sqlx::query("ALTER TABLE pg_shape DROP COLUMN label")
        .execute(store.pool())
        .await
        .unwrap();
    sqlx::query("UPDATE triad_projection_meta SET schema_hash = 'stale' WHERE name = 'PgShape' AND version = 1")
        .execute(store.pool())
        .await
        .unwrap();
    let blocked = ProjectionRunner::new(
        &App::new("pg").projection::<ShapeV1>(Lifecycle::Background),
        store.clone(),
    )
    .auto_migrate(false);
    let error = blocked.catch_up().await.unwrap_err();
    let ProjectionError::MigrationBlocked { sql, .. } = error else {
        panic!("expected way 1 to stop the projection, got {error}");
    };
    assert!(
        sql.contains("ADD COLUMN label") || sql.contains("label"),
        "{sql}"
    );
    assert!(
        sql.contains("will not start") || sql.contains("way 1"),
        "{sql}"
    );
}

async fn reset_shape(store: &PostgresStore) {
    for table in ["pg_shape", "pg_shape_v2"] {
        sqlx::query(&format!("DROP TABLE IF EXISTS {table}"))
            .execute(store.pool())
            .await
            .unwrap();
    }
    sqlx::query("DELETE FROM triad_projection_meta WHERE name = 'PgShape'")
        .execute(store.pool())
        .await
        .unwrap();
    sqlx::query("DELETE FROM triad_projection_aside WHERE projection = 'PgShape'")
        .execute(store.pool())
        .await
        .unwrap();
}

#[tokio::test]
async fn way2_serves_the_old_version_until_the_new_one_catches_up() {
    let _gate = GATE.lock().await;
    let Some(store) = store().await else { return };
    reset_shape(&store).await;
    for _ in 0..3 {
        let id = unique("v2");
        store
            .append_events("Item", &id, 0, &[added()])
            .await
            .unwrap();
    }
    let v1 = ProjectionRunner::new(
        &App::new("pg").projection::<ShapeV1>(Lifecycle::Background),
        store.clone(),
    );
    // The previous test may have left version 1 active. Reset by catching up on v1 first.
    let _ = v1.catch_up().await;
    let old = v1.rows("PgShape").await.unwrap();
    assert!(old.iter().any(|(_, row)| row.get("label").is_some()));
    let v2 = ProjectionRunner::new(
        &App::new("pg").projection::<ShapeV2>(Lifecycle::Background),
        store.clone(),
    )
    .batch_size(1);
    let step = v2.step("PgShape").await.unwrap();
    assert!(step.leader);
    assert!(
        !step.active,
        "reads stay on version 1 while version 2 is behind"
    );
    let during = v2.rows("PgShape").await.unwrap();
    assert!(
        during.iter().all(|(_, row)| row.get("title").is_none()),
        "reads still return the old shape: {during:?}"
    );
    v2.catch_up().await.unwrap();
    let after = v2.rows("PgShape").await.unwrap();
    assert!(after.iter().any(|(_, row)| row.get("title").is_some()));
    let stale = v2.stale_versions("PgShape").await.unwrap();
    assert!(stale.contains(&1), "{stale:?}");
    let views = v2.statuses().await.unwrap();
    let shape: Vec<_> = views.iter().filter(|view| view.name == "PgShape").collect();
    assert!(
        shape.iter().any(|view| view.version == 1 && !view.active),
        "the leftover version stays listed: {shape:?}"
    );
    assert!(shape.iter().any(|view| view.version == 2 && view.active));
}

#[tokio::test]
async fn two_connections_and_a_late_start_do_not_rewind_the_checkpoint() {
    let _gate = GATE.lock().await;
    let Some(first) = store().await else { return };
    let second = PostgresStore::connect(&std::env::var("TRIAD_TEST_DATABASE_URL").unwrap())
        .await
        .expect("second connect");
    second.migrate().await.unwrap();
    let stream = unique("lock");
    first
        .append_events("Item", &stream, 0, &[added()])
        .await
        .unwrap();
    let leader = ProjectionRunner::new(&count_app(), first.clone()).holder("leader");
    leader.catch_up().await.unwrap();
    let before = first.projection_metas("PgCount").await.unwrap();
    let position = before
        .iter()
        .find(|meta| meta.version == 1)
        .unwrap()
        .position;
    assert!(position > 0);
    let row = first
        .projection_row("PgCount", 1, &stream, Some("pg_count_rows"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row["n"], 1);

    assert!(leader.acquire("PgCount").await.unwrap());
    let other = ProjectionRunner::new(&count_app(), second.clone()).holder("other");
    assert!(
        !other.acquire("PgCount").await.unwrap(),
        "a second connection must not take a held advisory lock"
    );
    let skipped = other.catch_up().await.unwrap();
    assert!(!skipped[0].leader);
    leader.release("PgCount").await.unwrap();

    other.catch_up().await.unwrap();
    let after = second.projection_metas("PgCount").await.unwrap();
    let after_position = after
        .iter()
        .find(|meta| meta.version == 1)
        .unwrap()
        .position;
    assert_eq!(
        after_position, position,
        "the late replica rewound the checkpoint"
    );
    let still = second
        .projection_row("PgCount", 1, &stream, Some("pg_count_rows"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        still["n"], 1,
        "replaying from zero would fold the event again"
    );
}

#[tokio::test]
async fn a_dead_lock_session_can_be_taken_over() {
    let _gate = GATE.lock().await;
    let Some(holder) = store().await else { return };
    let taker = PostgresStore::connect(&std::env::var("TRIAD_TEST_DATABASE_URL").unwrap())
        .await
        .expect("taker");
    taker.migrate().await.unwrap();
    let before = advisory_pids(&taker).await;
    assert!(
        holder
            .projection_try_lock("PgCount", 1, "holder")
            .await
            .unwrap()
    );
    let after = advisory_pids(&taker).await;
    let pid = after
        .into_iter()
        .find(|pid| !before.contains(pid))
        .expect("the lock holder has a backend");
    // Without a timeout pg_terminate_backend only sends the signal, so the taker could try before
    // the backend has exited and released its lock. With one it waits for the exit (Postgres 14+).
    let terminated: bool = sqlx::query_scalar("SELECT pg_terminate_backend($1, 10000)")
        .bind(pid)
        .fetch_one(taker.pool())
        .await
        .unwrap();
    assert!(terminated, "the lock holder's backend exits within 10s");
    assert!(
        taker
            .projection_try_lock("PgCount", 1, "taker")
            .await
            .unwrap(),
        "Postgres releases a session advisory lock when the backend dies"
    );
    taker
        .projection_unlock("PgCount", 1, "taker")
        .await
        .unwrap();
}

async fn advisory_pids(store: &PostgresStore) -> Vec<i32> {
    sqlx::query_scalar(
        "SELECT pid FROM pg_locks \
         WHERE locktype = 'advisory' AND granted \
           AND database = (SELECT oid FROM pg_database WHERE datname = current_database())",
    )
    .fetch_all(store.pool())
    .await
    .unwrap()
}

#[tokio::test]
async fn prepare_refuses_triad_tables_and_tables_it_did_not_create() {
    let _gate = GATE.lock().await;
    let Some(store) = store().await else { return };
    let before: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = current_schema() AND table_name = 'triad_events'",
    )
    .fetch_one(store.pool())
    .await
    .unwrap();
    let column = vec![triad_core::ColumnDef {
        name: "n".into(),
        sql_type: "bigint".into(),
        nullable: true,
    }];
    let refused = store
        .projection_prepare_table(
            "triad_events",
            &column,
            triad_runtime::TableMigrate::Destructive,
        )
        .await;
    assert!(refused.is_err(), "triad_events must not be altered");
    let after: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = current_schema() AND table_name = 'triad_events'",
    )
    .fetch_one(store.pool())
    .await
    .unwrap();
    assert_eq!(before, after);
    assert!(
        before >= 12,
        "triad_events should still have its columns, got {before}"
    );

    let foreign = unique("foreign");
    sqlx::query(&format!("CREATE TABLE {foreign} (id int)"))
        .execute(store.pool())
        .await
        .unwrap();
    let outcome = store
        .projection_prepare_table(&foreign, &column, triad_runtime::TableMigrate::Destructive)
        .await
        .unwrap();
    assert!(
        matches!(outcome, triad_runtime::PrepareOutcome::Blocked { .. }),
        "{outcome:?}"
    );
    let columns: i64 =
        sqlx::query_scalar("SELECT count(*) FROM information_schema.columns WHERE table_name = $1")
            .bind(&foreign)
            .fetch_one(store.pool())
            .await
            .unwrap();
    assert_eq!(columns, 1, "a table triad did not create keeps its columns");
}

#[tokio::test]
async fn a_reserved_word_is_a_valid_column_name() {
    let _gate = GATE.lock().await;
    let Some(store) = store().await else { return };
    let table = unique("words");
    let columns = vec![triad_core::ColumnDef {
        name: "order".into(),
        sql_type: "text".into(),
        nullable: true,
    }];
    let created = store
        .projection_prepare_table(&table, &columns, triad_runtime::TableMigrate::Off)
        .await
        .unwrap();
    assert!(matches!(created, triad_runtime::PrepareOutcome::Created));
    sqlx::query(&format!(
        "INSERT INTO \"{table}\" (triad_key, triad_position, \"order\") VALUES ('a', 1, 'first')"
    ))
    .execute(store.pool())
    .await
    .unwrap();
    let row = store
        .projection_row("unused", 1, "a", Some(&table))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row["order"], "first");
}

async fn private_store() -> Option<(PostgresStore, sqlx::PgPool, String)> {
    let Ok(url) = std::env::var("TRIAD_TEST_DATABASE_URL") else {
        eprintln!("skipped: set TRIAD_TEST_DATABASE_URL to run Postgres projection tests");
        return None;
    };
    let name = unique("gapdb");
    let (base, _) = url.rsplit_once('/').expect("database url");
    let admin = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&format!("{base}/postgres"))
        .await
        .expect("admin connection");
    sqlx::query(&format!("CREATE DATABASE {name}"))
        .execute(&admin)
        .await
        .unwrap();
    let store = PostgresStore::connect(&format!("{base}/{name}"))
        .await
        .unwrap();
    store.migrate().await.unwrap();
    Some((store, admin, name))
}

async fn hold_log_row(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>) -> i64 {
    let event_id = unique("evt");
    sqlx::query_scalar(
        "INSERT INTO triad_log \
         (event_id, aggregate, stream_id, stream_version, schema_version, event_type, payload) \
         VALUES ($1, 'Item', 'held', 1, 1, 'Held', '{\"Held\":{}}') \
         RETURNING position",
    )
    .bind(event_id)
    .fetch_one(&mut **tx)
    .await
    .unwrap()
}

/// A background projection must not treat an empty page as the head while a transaction
/// holds a lower log position. `commit` fills the hole; otherwise the test rolls it back
/// and the projection skips it.
async fn background_projection_passes_a_gap(commit: bool) {
    let Some((store, admin, name)) = private_store().await else {
        return;
    };
    let mut tx = store.pool().begin().await.unwrap();
    let _gap = hold_log_row(&mut tx).await;
    let stream = unique("item");
    store
        .append_events("Item", &stream, 0, &[added()])
        .await
        .unwrap();

    let runner = ProjectionRunner::new(&count_app(), store.clone());
    let task = tokio::spawn(async move { runner.catch_up().await });
    tokio::time::sleep(Duration::from_millis(300)).await;
    let look = ProjectionRunner::new(&count_app(), store.clone());
    let early = look.rows("PgCount").await.unwrap();
    assert!(
        early.iter().all(|(key, _)| key != &stream),
        "the projection applied an event past an open gap: {early:?}"
    );
    if commit {
        tx.commit().await.unwrap();
    } else {
        tx.rollback().await.unwrap();
    }
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("catch_up finished after the gap closed")
        .unwrap()
        .unwrap();
    let rows = look.rows("PgCount").await.unwrap();
    let row = rows
        .iter()
        .find(|(key, _)| key == &stream)
        .expect("the projection caught up");
    assert_eq!(row.1["n"], 1);

    sqlx::query(&format!("DROP DATABASE {name} WITH (FORCE)"))
        .execute(&admin)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_background_projection_waits_on_an_open_gap_then_reads_it_after_commit() {
    background_projection_passes_a_gap(true).await;
}

#[tokio::test]
async fn a_background_projection_skips_a_gap_left_by_rollback() {
    background_projection_passes_a_gap(false).await;
}
