//! Integration tests against a real PostgreSQL. Skipped (pass trivially, with a note on
//! stderr) unless `TRIAD_TEST_DATABASE_URL` is set, so `cargo test` stays green without a DB:
//!
//! ```sh
//! TRIAD_TEST_DATABASE_URL=postgres://triad@localhost:5432/triad cargo test -p triad-store-postgres
//! ```

use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use axum::body::Body;
use axum::http::Request;
use bank::{Account, AccountCommand};
use http_body_util::BodyExt;
use ledger::{Ledger, LedgerCommand};
use serde_json::Value;
use tower::ServiceExt;
use triad_core::Ctx;
use triad_http::Api;
use triad_runtime::{ExecuteOptions, LogFilter, NewEvent, NewTimer, Runtime, Store, StoreError};
use triad_store_postgres::PostgresStore;

/// Tests that call `pending_outbox` claim rows table-wide, so they take this lock to avoid
/// claiming each other's rows when cargo runs them in parallel.
static OUTBOX: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Tests that assert how far a reader is behind the head of the global log, and the test that
/// floods the log from many writers, take this lock so one does not move the other's head.
static LOG_HEAD: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn store() -> Option<PostgresStore> {
    let Ok(url) = std::env::var("TRIAD_TEST_DATABASE_URL") else {
        eprintln!("skipped: set TRIAD_TEST_DATABASE_URL to run Postgres integration tests");
        return None;
    };
    let store = PostgresStore::connect(&url).await.expect("connect");
    store.migrate().await.expect("migrate");
    Some(store)
}

/// A stream id unique to this test run.
fn unique(prefix: &str) -> String {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!(
        "{prefix}-{nanos}-{}",
        COUNTER.fetch_add(1, Ordering::SeqCst)
    )
}

fn event(n: u64) -> NewEvent {
    NewEvent {
        event_type: "Deposited".into(),
        payload: serde_json::json!({ "Deposited": { "amount_cents": n } }),
    }
}

#[tokio::test]
async fn append_load_and_conflict() {
    let Some(store) = store().await else { return };
    let id = unique("acc");
    assert_eq!(
        store
            .append_events("Account", &id, 0, &[event(1), event(2)])
            .await
            .unwrap(),
        2
    );
    let loaded = store.load_events("Account", &id).await.unwrap();
    assert_eq!(loaded.iter().map(|e| e.version).collect::<Vec<_>>(), [1, 2]);
    let stale = store
        .append_events("Account", &id, 1, &[event(3)])
        .await
        .unwrap_err();
    assert!(matches!(stale, StoreError::Conflict { expected: 1 }));
}

#[tokio::test]
async fn concurrent_writers_one_wins() {
    let Some(store) = store().await else { return };
    let id = unique("race");
    let (first, second) = ([event(1)], [event(2)]);
    let (a, b) = tokio::join!(
        store.append_events("Account", &id, 0, &first),
        store.append_events("Account", &id, 0, &second),
    );
    let wins = [a.is_ok(), b.is_ok()].iter().filter(|ok| **ok).count();
    assert_eq!(wins, 1, "exactly one writer may win: {a:?} {b:?}");
    assert_eq!(store.load_events("Account", &id).await.unwrap().len(), 1);
}

#[tokio::test]
async fn runtime_round_trip_for_both_persistence_modes() {
    let Some(store) = store().await else { return };
    let bank_rt = Runtime::new(&bank::app(), store.clone());
    let id = unique("bank");
    let open = AccountCommand::Open {
        owner: "alice".into(),
        overdraft_limit_cents: 0,
    };
    bank_rt
        .execute::<Account>(&id, &open, &Ctx::default())
        .await
        .unwrap();
    let deposit = AccountCommand::Deposit {
        amount_cents: NonZeroU64::new(250).unwrap(),
    };
    let done = bank_rt
        .execute::<Account>(&id, &deposit, &Ctx::default())
        .await
        .unwrap();
    assert_eq!((done.version, done.state.balance_cents), (2, 250));

    let ledger_rt = Runtime::new(&ledger::app(), store.clone());
    let lid = unique("ledger");
    let record = LedgerCommand::Record {
        memo: "x".into(),
        amount_cents: 5,
    };
    ledger_rt
        .execute::<Ledger>(&lid, &record, &Ctx::default())
        .await
        .unwrap();
    let second = ledger_rt
        .execute::<Ledger>(&lid, &record, &Ctx::default())
        .await
        .unwrap();
    assert_eq!((second.version, second.state.total_cents), (2, 10));
    let row = store.load_state("Ledger", &lid).await.unwrap().unwrap();
    assert_eq!(row.0, 2);
}

#[tokio::test]
async fn outbox_is_written_with_the_change_and_can_be_marked() {
    let Some(store) = store().await else { return };
    let _serial = OUTBOX.lock().await;
    let id = unique("outbox");
    store
        .append_events("Account", &id, 0, &[event(9)])
        .await
        .unwrap();
    let pending = store.pending_outbox(10_000).await.unwrap();
    let mine: Vec<_> = pending.iter().filter(|m| m.stream_id == id).collect();
    assert_eq!(mine.len(), 1);
    store.mark_published(&[mine[0].id]).await.unwrap();
    // pending_outbox claims rows, so it cannot tell a published row from a still-leased one.
    // Check the column directly, then expire any leftover claims and confirm it stays gone.
    assert!(store.outbox_is_published(mine[0].id).await.unwrap());
    store.expire_outbox_claims().await.unwrap();
    let after = store.pending_outbox(10_000).await.unwrap();
    assert!(after.iter().all(|m| m.stream_id != id));
}

#[tokio::test]
async fn outbox_reads_the_payload_through_the_log_and_prunes_published_rows() {
    let Some(store) = store().await else { return };
    let _serial = OUTBOX.lock().await;
    let id = unique("prune");
    store
        .append_events("Account", &id, 0, &[event(4), event(5)])
        .await
        .unwrap();
    // The outbox row stores no payload copy; pending_outbox joins it from triad_log.
    let copies: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM triad_outbox WHERE stream_id = $1 AND payload IS NOT NULL",
    )
    .bind(&id)
    .fetch_one(store.pool())
    .await
    .unwrap();
    assert_eq!(copies, 0);
    let pending = store.pending_outbox(10_000).await.unwrap();
    let mine: Vec<_> = pending.iter().filter(|m| m.stream_id == id).collect();
    assert_eq!(mine.len(), 2);
    assert_eq!(mine[0].payload, event(4).payload);
    assert_eq!(mine[1].payload, event(5).payload);
    let ids: Vec<i64> = mine.iter().map(|m| m.id).collect();
    store.mark_published(&ids).await.unwrap();

    // Only rows published longer ago than the cut-off are deleted.
    sqlx::query("UPDATE triad_outbox SET published_at = now() - interval '2 days' WHERE id = $1")
        .bind(ids[0])
        .execute(store.pool())
        .await
        .unwrap();
    let pruned = store
        .prune_published_outbox(std::time::Duration::from_secs(24 * 3600))
        .await
        .unwrap();
    assert!(pruned >= 1);
    let left: Vec<i64> = sqlx::query_scalar("SELECT id FROM triad_outbox WHERE stream_id = $1")
        .bind(&id)
        .fetch_all(store.pool())
        .await
        .unwrap();
    assert_eq!(left, [ids[1]]);
}

#[tokio::test]
async fn event_ids_are_uuid_v7_and_unique() {
    let Some(store) = store().await else { return };
    let id = unique("uuid");
    store
        .append_events("Account", &id, 0, &[event(1), event(2)])
        .await
        .unwrap();
    let events = store.load_enriched("Account", &id).await.unwrap();
    for stored in &events {
        let parsed = uuid::Uuid::parse_str(&stored.event_id).expect("a UUID");
        assert_eq!(parsed.get_version_num(), 7);
    }
    assert_ne!(events[0].event_id, events[1].event_id);
    // The unique index rejects a second log row with the same id.
    let duplicate = sqlx::query(
        "INSERT INTO triad_log (event_id, aggregate, stream_id, stream_version, schema_version, \
         event_type, payload) VALUES ($1, 'Account', $2, 99, 1, 'Deposited', '{}')",
    )
    .bind(&events[0].event_id)
    .bind(&id)
    .execute(store.pool())
    .await;
    assert!(duplicate.is_err(), "event ids are unique in triad_log");
}

#[tokio::test]
async fn an_unmarked_row_is_claimable_again_after_the_lease_expires() {
    let Some(store) = store().await else { return };
    let _serial = OUTBOX.lock().await;
    let id = unique("lease");
    store
        .append_events("Account", &id, 0, &[event(1)])
        .await
        .unwrap();
    let first = store.pending_outbox(10_000).await.unwrap();
    let mine: Vec<_> = first.into_iter().filter(|m| m.stream_id == id).collect();
    assert_eq!(mine.len(), 1);
    assert!(!store.outbox_is_published(mine[0].id).await.unwrap());
    // Still leased: a second claim must not see it.
    let during = store.pending_outbox(10_000).await.unwrap();
    assert!(during.iter().all(|m| m.stream_id != id));
    store.expire_outbox_claims().await.unwrap();
    let again = store.pending_outbox(10_000).await.unwrap();
    let ids: Vec<i64> = again
        .iter()
        .filter(|m| m.stream_id == id)
        .map(|m| m.id)
        .collect();
    assert_eq!(ids, [mine[0].id]);
    store.mark_published(&ids).await.unwrap();
}

#[tokio::test]
async fn a_separate_password_is_applied_to_the_url() {
    let Ok(url) = std::env::var("TRIAD_TEST_DATABASE_URL") else {
        eprintln!("skipped: set TRIAD_TEST_DATABASE_URL to run Postgres integration tests");
        return;
    };
    // Take the password out of the URL and pass it separately, so a server that checks
    // passwords (the CI image uses scram-sha-256) only connects if that argument is applied.
    let (bare, password) = split_url_password(&url);
    let store = PostgresStore::connect_with_password(&bare, password.as_deref())
        .await
        .expect("connect");
    store.ping().await.expect("ping");
    assert!(
        PostgresStore::connect_with_password("not a url", None)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn multi_event_appends_get_one_outbox_version_per_event() {
    let Some(store) = store().await else { return };
    let _serial = OUTBOX.lock().await;
    let id = unique("multi");
    store
        .append_events("Account", &id, 0, &[event(1), event(2)])
        .await
        .unwrap();
    let pending = store.pending_outbox(10_000).await.unwrap();
    let versions: Vec<u64> = pending
        .iter()
        .filter(|m| m.stream_id == id)
        .map(|m| m.version)
        .collect();
    assert_eq!(versions, [1, 2]);
    let ids: Vec<i64> = pending
        .iter()
        .filter(|m| m.stream_id == id)
        .map(|m| m.id)
        .collect();
    store.mark_published(&ids).await.unwrap();
}

#[tokio::test]
async fn concurrent_relays_never_claim_the_same_rows() {
    let Some(store) = store().await else { return };
    let _serial = OUTBOX.lock().await;
    let id = unique("claim");
    let events: Vec<_> = (1..=20).map(event).collect();
    store
        .append_events("Account", &id, 0, &events)
        .await
        .unwrap();
    let (a, b) = tokio::join!(store.pending_outbox(10_000), store.pending_outbox(10_000));
    let mine = |batch: &Vec<triad_runtime::OutboxMessage>| -> Vec<i64> {
        batch
            .iter()
            .filter(|m| m.stream_id == id)
            .map(|m| m.id)
            .collect()
    };
    let (a, b) = (mine(&a.unwrap()), mine(&b.unwrap()));
    assert_eq!(a.len() + b.len(), 20, "every row claimed exactly once");
    assert!(a.iter().all(|x| !b.contains(x)), "no row claimed twice");
    // Claimed rows are not handed out again while the lease runs.
    let again = store.pending_outbox(10_000).await.unwrap();
    assert!(again.iter().all(|m| m.stream_id != id));
    let mut ids = a;
    ids.extend(b);
    store.mark_published(&ids).await.unwrap();
}

#[test]
fn split_url_password_keeps_the_host() {
    let (bare, password) = split_url_password("postgres://triad:triad@localhost:5432/triad");
    assert_eq!(bare, "postgres://triad@localhost:5432/triad");
    assert_eq!(password.as_deref(), Some("triad"));
    assert_eq!(
        split_url_password("postgres://localhost/triad"),
        ("postgres://localhost/triad".to_owned(), None)
    );
}

#[test]
fn default_acquire_timeout_fails_fast() {
    assert!(
        triad_store_postgres::PoolConfig::default().acquire_timeout
            <= std::time::Duration::from_secs(2)
    );
}

#[tokio::test]
async fn triad_migrations_leave_sqlx_migrations_alone() {
    let Some(store) = store().await else {
        return;
    };
    store.migrate().await.expect("second triad migrate");

    let dir = std::env::temp_dir().join(format!(
        "triad-app-mig-{}-{}",
        std::process::id(),
        unique("mig")
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("migrations")).unwrap();
    std::fs::write(
        dir.join("migrations/20261203120000_app.sql"),
        "CREATE TABLE IF NOT EXISTS app_notes (id INT PRIMARY KEY);\n",
    )
    .unwrap();
    let app = sqlx::migrate::Migrator::new(dir.join("migrations"))
        .await
        .expect("app migrator");
    app.run(store.pool())
        .await
        .expect("app migrate after triad");
    app.run(store.pool())
        .await
        .expect("app migrate second boot");
    store.migrate().await.expect("triad migrate after the app");

    let sqlx_versions: Vec<i64> =
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations ORDER BY version")
            .fetch_all(store.pool())
            .await
            .unwrap();
    assert_eq!(
        sqlx_versions,
        vec![20_261_203_120_000],
        "triad must not write the application's migration table: {sqlx_versions:?}"
    );
    let triad_has_app: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM triad_schema_migrations WHERE version = 20261203120000",
    )
    .fetch_one(store.pool())
    .await
    .unwrap();
    assert_eq!(
        triad_has_app, 0,
        "the app migration must not land in triad's table"
    );
    let triad_versions: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM triad_schema_migrations")
        .fetch_one(store.pool())
        .await
        .unwrap();
    assert!(triad_versions >= 3, "triad recorded its own migrations");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn upgrade_from_a_0_1_0_database_that_used_sqlx_migrations() {
    let Ok(url) = std::env::var("TRIAD_TEST_DATABASE_URL") else {
        eprintln!("skipped: set TRIAD_TEST_DATABASE_URL to run Postgres integration tests");
        return;
    };
    let name = unique("upgrade").replace('-', "_");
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

    let dir = std::env::temp_dir().join(format!("triad-old-mig-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("migrations")).unwrap();
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    for file in [
        "20261203000001_triad_store.sql",
        "20261203000002_outbox_claim.sql",
    ] {
        std::fs::copy(src.join(file), dir.join("migrations").join(file)).unwrap();
    }
    sqlx::migrate::Migrator::new(dir.join("migrations"))
        .await
        .unwrap()
        .run(store.pool())
        .await
        .expect("0.1.0 migrator");

    store.migrate().await.expect("adopt the 0.1.0 database");
    store
        .migrate()
        .await
        .expect("second boot after the upgrade");
    store
        .append_events("Account", "legacy", 0, &[event(4)])
        .await
        .unwrap();
    let loaded = store.load_events("Account", "legacy").await.unwrap();
    assert_eq!(loaded.len(), 1);
    let page = store.read_all(0, 10).await.unwrap();
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].schema_version, 1);
    assert!(!page[0].event_id.is_empty());

    let old_rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM _sqlx_migrations")
        .fetch_one(store.pool())
        .await
        .unwrap();
    assert_eq!(old_rows, 2, "0.1.0 rows stay in _sqlx_migrations");
    let new_rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM triad_schema_migrations")
        .fetch_one(store.pool())
        .await
        .unwrap();
    assert!(new_rows >= 3, "the new table records every triad migration");
    sqlx::query(&format!("DROP DATABASE {name} WITH (FORCE)"))
        .execute(&admin)
        .await
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Splits `postgres://user:password@host/db` into a URL without the password and that password.
fn split_url_password(url: &str) -> (String, Option<String>) {
    let Some((scheme, rest)) = url.split_once("://") else {
        return (url.to_owned(), None);
    };
    let Some((userinfo, host)) = rest.split_once('@') else {
        return (url.to_owned(), None);
    };
    let Some((user, password)) = userinfo.split_once(':') else {
        return (url.to_owned(), None);
    };
    (
        format!("{scheme}://{user}@{host}"),
        Some(password.to_owned()),
    )
}

#[tokio::test]
async fn acquire_timeout_is_the_configured_budget() {
    let Ok(url) = std::env::var("TRIAD_TEST_DATABASE_URL") else {
        eprintln!("skipped: set TRIAD_TEST_DATABASE_URL to run Postgres integration tests");
        return;
    };
    let store = triad_store_postgres::PostgresStore::connect_with(
        &url,
        triad_store_postgres::PoolConfig {
            max_connections: 1,
            acquire_timeout: std::time::Duration::from_millis(200),
            idle_timeout: None,
        },
    )
    .await
    .expect("connect");
    let held = store
        .pool()
        .acquire()
        .await
        .expect("hold the only connection");
    let started = std::time::Instant::now();
    let err = store.ping().await.expect_err("pool is exhausted");
    let elapsed = started.elapsed();
    drop(held);
    assert!(
        elapsed < std::time::Duration::from_secs(2),
        "acquire waited {elapsed:?}; error was {err}"
    );
    assert!(err.to_string().contains("store error"), "{err}");
}

#[tokio::test]
async fn read_all_returns_events_in_position_order() {
    let Some(store) = store().await else {
        return;
    };
    let id = unique("log");
    let _log = LOG_HEAD.lock().await;
    let start = store.log_head().await.unwrap();
    store
        .append_events("Account", &id, 0, &[event(1)])
        .await
        .unwrap();
    // Another test can hold a lower position open. read_all waits there, so poll until
    // this stream's row is visible rather than treating one short page as the whole log.
    let page = read_until(&store, start, |page| {
        page.iter().any(|row| row.stream_id == id)
    })
    .await;
    let mine: Vec<_> = page.iter().filter(|row| row.stream_id == id).collect();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].schema_version, 1);
    assert!(!mine[0].event_id.is_empty());
    assert!(mine[0].position > 0);
}

#[tokio::test]
async fn an_idempotency_key_commits_once_and_rejects_a_different_command() {
    let Some(store) = store().await else {
        return;
    };
    let rt = std::sync::Arc::new(Runtime::new(&bank::app(), store));
    let id = unique("idem");
    let open = AccountCommand::Open {
        owner: "ada".into(),
        overdraft_limit_cents: 0,
    };
    let options = ExecuteOptions::idempotent(format!("open-{id}"));
    let first_ctx = Ctx::new(0);
    let second_ctx = Ctx::new(1);
    let (left, right) = tokio::join!(
        rt.execute_with::<Account>(&id, &open, &first_ctx, options.clone()),
        rt.execute_with::<Account>(&id, &open, &second_ctx, options.clone()),
    );
    let left = left.expect("first writer");
    let right = right.expect("second writer replays");
    assert_eq!(left.version, 1);
    assert_eq!(right.version, 1);
    assert_eq!(rt.load::<Account>(&id).await.unwrap().version, 1);
    let other = AccountCommand::Open {
        owner: "bob".into(),
        overdraft_limit_cents: 0,
    };
    let err = rt
        .execute_with::<Account>(&id, &other, &Ctx::new(2), options)
        .await
        .unwrap_err();
    assert_eq!(err.code(), "triad.idempotency_mismatch");
}

#[tokio::test]
async fn timers_follow_the_caller_clock_and_projections_checkpoint() {
    let Some(store) = store().await else {
        return;
    };
    let versions: Vec<i64> =
        sqlx::query_scalar("SELECT version FROM triad_schema_migrations ORDER BY version")
            .fetch_all(store.pool())
            .await
            .unwrap();
    assert!(
        versions.contains(&20261203000004),
        "followers migration missing: {versions:?}"
    );
    let tables: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.tables \
         WHERE table_name IN ('triad_checkpoints', 'triad_idempotency', 'triad_timers') \
         AND table_schema = current_schema()",
    )
    .fetch_one(store.pool())
    .await
    .unwrap();
    assert_eq!(tables, 3);

    let id = unique("timed");
    let rt = Runtime::new(&bank::app(), store);
    rt.execute::<Account>(
        &id,
        &AccountCommand::Open {
            owner: "ada".into(),
            overdraft_limit_cents: 0,
        },
        &Ctx::new(0),
    )
    .await
    .unwrap();
    let timer_id = unique("timer");
    let due = 50_i64;
    let timer = NewTimer {
        id: timer_id.clone(),
        due_ms: due,
        aggregate: "Account".into(),
        stream_id: id.clone(),
        command: serde_json::json!({"Deposit": {"amount_cents": 25}}),
    };
    triad_runtime::schedule(rt.store(), &timer).await.unwrap();
    triad_runtime::schedule(rt.store(), &timer).await.unwrap();
    let early = rt
        .store()
        .claim_due_timers(due - 1, 1_000, 100)
        .await
        .unwrap();
    assert!(early.iter().all(|row| row.id != timer_id));
    let claimed = rt.store().claim_due_timers(due, 1_000, 100).await.unwrap();
    assert!(claimed.iter().any(|row| row.id == timer_id));
    let held = rt
        .store()
        .claim_due_timers(due + 10, 1_000, 100)
        .await
        .unwrap();
    assert!(held.iter().all(|row| row.id != timer_id));
    let again = rt
        .store()
        .claim_due_timers(due + 1_000, 1_000, 100)
        .await
        .unwrap();
    assert!(again.iter().any(|row| row.id == timer_id));
    let runtime = &rt;
    let fired = triad_runtime::fire_due(rt.store(), due + 2_000, 1_000, 100, |due_timer| {
        let stream_id = due_timer.stream_id.clone();
        let command = due_timer.command.clone();
        let key = due_timer.id.clone();
        let mine = key == timer_id;
        async move {
            if !mine {
                return Ok(());
            }
            let command: AccountCommand = serde_json::from_value(command).unwrap();
            runtime
                .execute_with::<Account>(
                    &stream_id,
                    &command,
                    &Ctx::new(due + 2_000),
                    ExecuteOptions::idempotent(key),
                )
                .await
                .map(|_| ())
                .map_err(|err| err.to_string())
        }
    })
    .await
    .unwrap();
    assert!(fired >= 1);
    assert_eq!(
        rt.load::<Account>(&id).await.unwrap().state.balance_cents,
        25
    );
    let finished = rt
        .store()
        .claim_due_timers(due + 5_000, 1_000, 100)
        .await
        .unwrap();
    assert!(finished.iter().all(|row| row.id != timer_id));

    let name = unique("proj");
    let _log = LOG_HEAD.lock().await;
    // Start near the head so a long-lived test database does not need many pages.
    let head = rt.store().log_head().await.unwrap();
    rt.store()
        .write_checkpoint(&name, head.saturating_sub(5))
        .await
        .unwrap();
    // A hole from another test's open transaction keeps lag above zero until it ends.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let report = loop {
        let report = triad_runtime::project(rt.store(), &name, 10_000, |_| {})
            .await
            .unwrap();
        if report.lag == 0 {
            break report;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "projection stayed behind the head: {report:?}, waiting at {:?}",
            rt.store().waiting_position()
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    };
    assert!(report.position > 0);
    let idle = triad_runtime::project(rt.store(), &name, 10_000, |_| {})
        .await
        .unwrap();
    assert_eq!(idle.applied, 0);
}

/// Regression test for issue 6: `read_all` must never skip an event because a transaction
/// that took a lower log position committed after one that took a higher position.
///
/// Many writers append concurrently while a reader pages through the log with a cursor, the
/// way `project` and `drive_policy` do. Every event must be seen exactly once.
#[tokio::test]
async fn read_all_never_skips_events_committed_out_of_order() {
    let Ok(url) = std::env::var("TRIAD_TEST_DATABASE_URL") else {
        eprintln!("skipped: set TRIAD_TEST_DATABASE_URL to run Postgres integration tests");
        return;
    };
    let config = triad_store_postgres::PoolConfig {
        max_connections: 24,
        acquire_timeout: std::time::Duration::from_secs(10),
        ..triad_store_postgres::PoolConfig::default()
    };
    let store = PostgresStore::connect_with(&url, config)
        .await
        .expect("connect");
    store.migrate().await.expect("migrate");
    let _log = LOG_HEAD.lock().await;
    let prefix = unique("gap");
    let writers = 16u32;
    let per_writer = 100u64;
    let start = store.log_head().await.unwrap();

    let mut handles = Vec::new();
    for w in 0..writers {
        let store = store.clone();
        let stream = format!("{prefix}-{w}");
        handles.push(tokio::spawn(async move {
            for n in 0..per_writer {
                store
                    .append_events("Account", &stream, n, &[event(n + 1)])
                    .await
                    .expect("append");
            }
        }));
    }

    let expected = u64::from(writers) * per_writer;
    let mut cursor = start;
    let mut seen = std::collections::HashSet::new();
    // An empty page can mean "waiting at a gap". Once the writers have finished and nothing
    // is waiting, a second empty page means the cursor has moved on: assert immediately
    // instead of burning the deadline when events were skipped.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let mut idle_passes = 0u32;
    loop {
        if std::time::Instant::now() > deadline {
            panic!(
                "timed out with {} of {expected} events; cursor {cursor}; waiting at {:?}",
                seen.len(),
                store.waiting_position()
            );
        }
        let page = store.read_all(cursor, 7).await.expect("read_all");
        for record in &page {
            assert!(record.position > cursor, "positions only move forward");
            cursor = record.position;
            if record.stream_id.starts_with(&prefix) {
                assert!(seen.insert(record.event_id.clone()), "event seen twice");
            }
        }
        let writers_done = handles.iter().all(tokio::task::JoinHandle::is_finished);
        if seen.len() as u64 == expected && writers_done {
            break;
        }
        if writers_done && page.is_empty() && store.waiting_position().is_none() {
            idle_passes += 1;
            assert!(
                idle_passes < 2,
                "cursor {cursor} moved past events that committed later: saw {} of {expected}",
                seen.len()
            );
        } else {
            idle_passes = 0;
        }
        if page.is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
    }
    for handle in handles {
        handle.await.unwrap();
    }
    assert_eq!(
        seen.len() as u64,
        expected,
        "the reader's cursor moved past events that committed later"
    );
    // Leave no unpublished outbox rows behind for the outbox tests to page through.
    sqlx::query("UPDATE triad_outbox SET published_at = now() WHERE stream_id LIKE $1")
        .bind(format!("{prefix}-%"))
        .execute(store.pool())
        .await
        .unwrap();
}

#[tokio::test]
async fn changes_wake_after_a_commit_and_readers_catch_up_with_read_all() {
    let Some(store) = store().await else { return };
    let _log = LOG_HEAD.lock().await;
    let mut changes = store.changes().expect("PostgresStore signals changes");
    // The first wake-up says the listener is connected.
    tokio::time::timeout(std::time::Duration::from_secs(5), changes.changed())
        .await
        .expect("listener connects")
        .unwrap();
    changes.borrow_and_update();
    let cursor = store.log_head().await.unwrap();

    let rt = Runtime::new(&bank::app(), store.clone());
    let id = unique("live");
    let open = AccountCommand::Open {
        owner: "ada".into(),
        overdraft_limit_cents: 0,
    };
    rt.execute::<Account>(&id, &open, &Ctx::new(0))
        .await
        .unwrap();

    tokio::time::timeout(std::time::Duration::from_secs(5), changes.changed())
        .await
        .expect("a NOTIFY arrives after the commit")
        .unwrap();
    // read_all stops at a hole another test is still filling, so wait until this event shows.
    let records = read_until(&store, cursor, |page| {
        page.iter().any(|r| r.stream_id == id)
    })
    .await;
    assert!(
        records.iter().any(|r| r.stream_id == id),
        "read_all sees the new event"
    );
}

#[tokio::test]
async fn listen_connection_reconnects_and_wakes_after_a_drop() {
    let Some(store) = store().await else { return };
    let _log = LOG_HEAD.lock().await;
    let mut changes = store.changes().expect("PostgresStore signals changes");
    tokio::time::timeout(std::time::Duration::from_secs(5), changes.changed())
        .await
        .expect("listener connects")
        .unwrap();
    changes.borrow_and_update();
    let killed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM ( \
            SELECT pg_terminate_backend(pid) FROM pg_stat_activity \
            WHERE datname = current_database() AND pid <> pg_backend_pid() \
              AND query ILIKE 'LISTEN%' \
         ) t",
    )
    .fetch_one(store.pool())
    .await
    .unwrap();
    assert!(
        killed >= 1,
        "the LISTEN backend should have been terminated"
    );
    tokio::time::timeout(std::time::Duration::from_secs(10), changes.changed())
        .await
        .expect("a wake-up after the LISTEN connection was re-established")
        .unwrap();
}

/// Polls `read_all` until `ready` or five seconds pass. A missing position is not the end of the log.
async fn read_until(
    store: &PostgresStore,
    after: u64,
    mut ready: impl FnMut(&[triad_runtime::LogRecord]) -> bool,
) -> Vec<triad_runtime::LogRecord> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let page = store.read_all(after, 10_000).await.expect("read_all");
        if ready(&page) {
            return page;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "read_all did not reach the expected row; waiting at {:?}",
            store.waiting_position()
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

/// Inserts one log row inside `tx` and returns its position. The row stays invisible until
/// `tx` commits, which is how a reader observes a gap.
async fn insert_held_log_row(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, stream: &str) -> i64 {
    let event_id = unique("evt");
    sqlx::query_scalar(
        "INSERT INTO triad_log \
         (event_id, aggregate, stream_id, stream_version, schema_version, event_type, payload) \
         VALUES ($1, 'Account', $2, 1, 1, 'Deposited', '{\"Deposited\":{\"amount_cents\":1}}') \
         RETURNING position",
    )
    .bind(&event_id)
    .bind(stream)
    .fetch_one(&mut **tx)
    .await
    .expect("insert held log row")
}

async fn mark_stream_published(store: &PostgresStore, stream_id: &str) {
    sqlx::query("UPDATE triad_outbox SET published_at = now() WHERE stream_id = $1")
        .bind(stream_id)
        .execute(store.pool())
        .await
        .unwrap();
}

/// A rolled-back insert consumes a log position and never fills it. Readers must skip that
/// hole once no transaction that could still write it is open, including a store that has
/// just started and only knows the caller's checkpoint.
#[tokio::test]
async fn read_all_skips_a_gap_left_by_a_rolled_back_write() {
    let Some(store) = store().await else { return };
    let _log = LOG_HEAD.lock().await;
    let held = unique("rolled-gap");
    let mut tx = store.pool().begin().await.unwrap();
    let position = insert_held_log_row(&mut tx, &held).await;
    let gap = u64::try_from(position).unwrap();
    assert!(gap >= 1);
    // A projection's checkpoint is the last position it consumed. After a restart the store
    // has forgotten every hole and finds this one again by reading from here.
    let checkpoint = gap - 1;
    tx.rollback().await.unwrap();

    let later = unique("rolled-later");
    store
        .append_events("Account", &later, 0, &[event(1)])
        .await
        .unwrap();

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let page = store.read_all(checkpoint, 500).await.unwrap();
        assert!(
            page.iter().all(|record| record.position != gap),
            "rolled-back position {gap} was returned"
        );
        if page.iter().any(|record| record.stream_id == later) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "reader never skipped the rolled-back gap {gap}; waiting at {:?}",
            store.waiting_position()
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    // A new store has an empty gap list. It must notice the hole again from the checkpoint
    // and skip it, without ever returning the rolled-back position. Another test's open
    // transaction can make the first read wait, so poll.
    let restarted = PostgresStore::from_pool(store.pool().clone());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let page = restarted.read_all(checkpoint, 500).await.unwrap();
        assert!(
            page.iter().all(|record| record.position != gap),
            "restarted store returned rolled-back position {gap}"
        );
        if page.iter().any(|record| record.stream_id == later) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "a restarted store did not find the hole from the checkpoint and skip it; waiting at {:?}",
            restarted.waiting_position()
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    mark_stream_published(&store, &later).await;
}

/// An open transaction that has taken a position makes readers wait at that hole. They must
/// not skip it, and they must continue once the transaction commits.
#[tokio::test]
async fn read_all_waits_on_a_gap_held_by_an_open_transaction() {
    let Some(store) = store().await else { return };
    let _log = LOG_HEAD.lock().await;
    let held = unique("open-gap");
    let mut tx = store.pool().begin().await.unwrap();
    let position = insert_held_log_row(&mut tx, &held).await;
    let gap = u64::try_from(position).unwrap();
    assert!(gap >= 1);
    let checkpoint = gap - 1;

    let later = unique("open-later");
    store
        .append_events("Account", &later, 0, &[event(1)])
        .await
        .unwrap();

    for _ in 0..5 {
        let page = store.read_all(checkpoint, 50).await.unwrap();
        assert!(
            page.iter().all(|record| record.position < gap),
            "reader moved past open gap {gap}: {page:?}"
        );
        assert_eq!(store.waiting_position(), Some(gap));
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    let restarted = PostgresStore::from_pool(store.pool().clone());
    let page = restarted.read_all(checkpoint, 50).await.unwrap();
    assert!(
        page.iter().all(|record| record.position < gap),
        "a restarted store skipped the open gap"
    );
    assert_eq!(
        restarted.waiting_position(),
        Some(gap),
        "a restarted store did not rediscover the hole from the checkpoint"
    );

    tx.commit().await.unwrap();

    let page = store.read_all(checkpoint, 50).await.unwrap();
    assert!(
        page.iter().any(|record| record.position == gap),
        "the committed row at {gap} was not read"
    );
    assert!(
        page.iter().any(|record| record.stream_id == later),
        "reader did not continue after the gap was filled"
    );
    mark_stream_published(&store, &later).await;
}

/// A rollback does not `NOTIFY`. Readers stopped on that hole must still be woken, and an
/// empty page while the hole is open is not the end of the log (the read #30's runner and
/// inline fold do when they stop on an empty `read_all`).
#[tokio::test]
async fn a_rollback_wakes_readers_and_an_empty_page_is_not_caught_up() {
    let Ok(url) = std::env::var("TRIAD_TEST_DATABASE_URL") else {
        eprintln!("skipped: set TRIAD_TEST_DATABASE_URL to run Postgres integration tests");
        return;
    };
    let name = unique("wake").replace('-', "_");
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

    let mut changes = store.changes().expect("signals changes");
    tokio::time::timeout(std::time::Duration::from_secs(5), changes.changed())
        .await
        .expect("listener connects")
        .unwrap();
    changes.borrow_and_update();

    let held = unique("wake-gap");
    let mut tx = store.pool().begin().await.unwrap();
    let gap = u64::try_from(insert_held_log_row(&mut tx, &held).await).unwrap();
    let checkpoint = gap - 1;
    let later = unique("wake-later");
    store
        .append_events("Account", &later, 0, &[event(1)])
        .await
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(5), changes.changed())
        .await
        .expect("the committed event notifies")
        .unwrap();
    changes.borrow_and_update();

    // The runner in #30 stops when `read_all` returns an empty page. That page is not the
    // end of the log while the hole is open: the later event is already committed.
    let first = store.read_all(checkpoint, 50).await.unwrap();
    assert!(
        first.iter().all(|record| record.position < gap),
        "first read moved past the open hole: {first:?}"
    );
    assert!(
        store.waiting_position().is_some(),
        "an empty page with a hole open must say it is waiting"
    );

    tx.rollback().await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(1), changes.changed())
        .await
        .expect("a rollback wakes readers within a second; it does not wait out the listen timeout")
        .unwrap();
    let page = store.read_all(checkpoint, 50).await.unwrap();
    assert!(page.iter().all(|record| record.position != gap));
    assert!(
        page.iter().any(|record| record.stream_id == later),
        "after the wake, the read continues past the rolled-back hole"
    );
    assert!(store.waiting_position().is_none());

    sqlx::query(&format!("DROP DATABASE {name} WITH (FORCE)"))
        .execute(&admin)
        .await
        .unwrap();
}

/// One reader moving past a hole must not throw away the transaction id another reader noted.
#[tokio::test]
async fn an_ahead_reader_does_not_forget_a_gap_another_reader_is_waiting_on() {
    let Some(store) = store().await else { return };
    let _log = LOG_HEAD.lock().await;
    let held = unique("shared-gap");
    let mut tx = store.pool().begin().await.unwrap();
    let gap = u64::try_from(insert_held_log_row(&mut tx, &held).await).unwrap();
    let checkpoint = gap - 1;
    let later = unique("shared-later");
    store
        .append_events("Account", &later, 0, &[event(1)])
        .await
        .unwrap();

    let behind = store.read_all(checkpoint, 20).await.unwrap();
    assert!(behind.iter().all(|record| record.position < gap));
    assert_eq!(store.waiting_position(), Some(gap));

    // This cursor is already past the hole. It must not clear the note.
    let _ahead = store.read_all(gap, 20).await.unwrap();
    assert_eq!(
        store.waiting_position(),
        Some(gap),
        "the reader that started past the hole dropped the other reader's note"
    );
    let again = store.read_all(checkpoint, 20).await.unwrap();
    assert!(
        again.iter().all(|record| record.position < gap),
        "forgetting the note let the behind reader skip an open hole"
    );

    tx.rollback().await.unwrap();
    mark_stream_published(&store, &later).await;
}

/// The transaction holding the hole can have a *newer* transaction id than the one that commits
/// past it: ids are handed out at a transaction's first write, positions at its last. On
/// PostgreSQL 16 the snapshot taken here is `xmin:xmin:` with an empty list, so a comparison
/// against that snapshot is true while the holder is still open. Readers must still wait, and
/// they must see the hole's row after the holder commits.
#[tokio::test]
async fn read_all_waits_on_a_gap_held_by_a_newer_open_transaction() {
    let Some(store) = store().await else { return };
    let _log = LOG_HEAD.lock().await;

    // `older` gets its transaction id first, but takes its position last.
    let mut older = store.pool().begin().await.unwrap();
    sqlx::query("SELECT pg_current_xact_id()")
        .execute(&mut *older)
        .await
        .unwrap();
    let mut newer = store.pool().begin().await.unwrap();
    sqlx::query("SELECT pg_current_xact_id()")
        .execute(&mut *newer)
        .await
        .unwrap();

    let held = unique("newer-gap");
    let gap = u64::try_from(insert_held_log_row(&mut newer, &held).await).unwrap();
    let later = unique("older-later");
    let past = u64::try_from(insert_held_log_row(&mut older, &later).await).unwrap();
    assert!(past > gap);
    older.commit().await.unwrap();

    let page = store.read_all(gap - 1, 50).await.unwrap();
    let skipped = page.iter().any(|record| record.position == past);

    newer.commit().await.unwrap();
    assert!(
        !skipped,
        "reader skipped gap {gap} while the transaction holding it was still open: {page:?}"
    );

    let closed = store.read_all(gap - 1, 50).await.unwrap();
    assert!(
        closed.iter().any(|record| record.position == gap),
        "the hole did not close after its holder committed: {closed:?}"
    );
    assert!(
        closed.iter().any(|record| record.position == past),
        "the later row stayed hidden after the hole closed: {closed:?}"
    );
}

/// The dev dashboard's filtered log must not list a committed row that sits past an open hole.
#[tokio::test]
async fn read_filtered_hides_rows_past_an_open_hole() {
    let Some(store) = store().await else { return };
    let _log = LOG_HEAD.lock().await;

    let mut held = store.pool().begin().await.unwrap();
    sqlx::query("SELECT pg_current_xact_id()")
        .execute(&mut *held)
        .await
        .unwrap();
    let gap = u64::try_from(insert_held_log_row(&mut held, &unique("filtered-gap")).await).unwrap();
    let later = unique("filtered-later");
    store
        .append_events("Account", &later, 0, &[event(1)])
        .await
        .unwrap();

    let page = store
        .read_filtered(&LogFilter {
            after_position: gap - 1,
            limit: 50,
            ..LogFilter::default()
        })
        .await
        .unwrap();
    assert!(
        page.iter().all(|record| record.position < gap),
        "filtered page showed rows past open hole {gap}: {page:?}"
    );
    assert!(
        store.waiting_position().is_some(),
        "the filtered read did not note the hole"
    );

    held.rollback().await.unwrap();
}

/// The JSON stream page must report a hole on the request that discovers it.
///
/// `read_filtered` notes the hole while it drops rows past it. Sampling `gap_wait` before
/// that read leaves `waiting_at` null and the short timeline looking finished.
#[tokio::test]
async fn the_stream_page_reports_a_hole_on_the_request_that_finds_it() {
    let Some(store) = store().await else { return };
    let _log = LOG_HEAD.lock().await;

    let id = unique("hole-stream");
    store
        .append_events("Account", &id, 0, &[event(1)])
        .await
        .unwrap();
    let mut held = store.pool().begin().await.unwrap();
    sqlx::query("SELECT pg_current_xact_id()")
        .execute(&mut *held)
        .await
        .unwrap();
    let gap =
        u64::try_from(insert_held_log_row(&mut held, &unique("held-for-stream")).await).unwrap();
    store
        .append_events("Account", &id, 1, &[event(2)])
        .await
        .unwrap();
    assert!(
        store.waiting_position().is_none(),
        "a fresh store has not seen the hole yet"
    );

    let app = Api::new(Arc::new(Runtime::new(&bank::app(), store.clone())))
        .aggregate::<Account>()
        .dev_dashboard()
        .build();
    let response = app
        .oneshot(
            Request::get(format!("/_triad/streams/Account/{id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    // An older open hole in this shared database is the one the page stops on. Either way
    // this request is what notes it: `waiting_position` was none before the GET.
    let waiting = body["waiting_at"]
        .as_u64()
        .unwrap_or_else(|| panic!("the discovering request left waiting_at null: {body}"));
    assert!(
        waiting <= gap,
        "waiting at {waiting}, our hole is {gap}: {body}"
    );
    assert!(body["waiting_ms"].as_u64().is_some(), "{body}");
    assert_eq!(body["truncated"], false, "{body}");
    assert_eq!(
        body["version"], 2,
        "the version is the stream's, including the row past the hole: {body}"
    );
    let records = body["records"].as_array().unwrap();
    assert!(
        records
            .iter()
            .all(|record| record["position"].as_u64().unwrap() < waiting),
        "a row at or after the hole was shown: {body}"
    );
    assert!(
        records
            .iter()
            .all(|record| record["stream_version"].as_u64().unwrap() < 2),
        "the event past the hole is still on the timeline: {body}"
    );

    held.rollback().await.unwrap();
}
