//! Integration tests against a real PostgreSQL. Skipped (pass trivially, with a note on
//! stderr) unless `TRIAD_TEST_DATABASE_URL` is set, so `cargo test` stays green without a DB:
//!
//! ```sh
//! TRIAD_TEST_DATABASE_URL=postgres://triad@localhost:5432/triad cargo test -p triad-store-postgres
//! ```

use std::num::NonZeroU64;
use std::sync::atomic::{AtomicU32, Ordering};

use bank::{Account, AccountCommand};
use ledger::{Ledger, LedgerCommand};
use triad_core::Ctx;
use triad_runtime::{NewEvent, Runtime, Store, StoreError};
use triad_store_postgres::PostgresStore;

/// Tests that call `pending_outbox` claim rows table-wide, so they take this lock to avoid
/// claiming each other's rows when cargo runs them in parallel.
static OUTBOX: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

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
    store
        .append_events("Account", &id, 0, &[event(1)])
        .await
        .unwrap();
    let page = store.read_all(0, 10_000).await.unwrap();
    let mine: Vec<_> = page.iter().filter(|row| row.stream_id == id).collect();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].schema_version, 1);
    assert!(!mine[0].event_id.is_empty());
    assert!(mine[0].position > 0);
}
