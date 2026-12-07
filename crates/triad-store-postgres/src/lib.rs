#![doc = include_str!("../README.md")]
//!
//! `triad-store-postgres`: the [`Store`] port on PostgreSQL (sqlx, rustls).
//!
//! Tables (see `migrations/`): `triad_events` (event-sourced streams), `triad_states`
//! (state-stored rows), `triad_outbox` (written in the same transaction as every change) and
//! `triad_log` (global position for projections; includes state-stored events).
//! Concurrency is optimistic: a writer that loaded an old version gets
//! [`StoreError::Conflict`].
//!
//! Migrations are applied to `triad_schema_migrations`, not sqlx's `_sqlx_migrations`, so an
//! application can run `sqlx::migrate!` against the same database.
//!
//! ```no_run
//! # async fn demo() -> Result<(), triad_runtime::StoreError> {
//! let store = triad_store_postgres::PostgresStore::connect("postgres://triad@localhost/triad").await?;
//! store.migrate().await?;
//! # Ok(()) }
//! ```

mod explore;
mod projections;

#[doc(hidden)]
pub use projections::projection_commit_rolls_back;

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::Value;
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};
use sqlx::{Acquire, Postgres, Row, Transaction};
use triad_runtime::{
    EnrichedEvent, EventMeta, EventWrite, LogRecord, NewEvent, OutboxMessage, Store, StoreError,
    StoredEvent, new_event_id,
};

/// Session advisory lock taken for the whole of [`PostgresStore::migrate`].
///
/// One connection holds it, so two processes starting together cannot both insert the same
/// version. It is not sqlx's `_sqlx_migrations` lock.
const MIGRATE_LOCK: i64 = 7_482_190_001;

/// Columns of one `triad_log` row, in the order [`log_record_from_row`] reads them.
const LOG_SELECT: &str = "position, event_id, aggregate, stream_id, stream_version, schema_version, \
     event_type, payload, actor, tenant, correlation_id, causation_id, \
     (EXTRACT(EPOCH FROM recorded_at) * 1000)::bigint AS recorded_at_ms";

/// Name of the table triad's own migrations are recorded in.
///
/// This is deliberately not `_sqlx_migrations`. An application that also uses sqlx migrations
/// keeps that table for itself; the two migrators do not see each other's versions.
pub const MIGRATION_TABLE: &str = "triad_schema_migrations";

/// Pool settings for [`PostgresStore::connect`] and [`PostgresStore::connect_with`].
///
/// The default acquire timeout is 2 seconds. sqlx's own default is 30 seconds, which makes a
/// database outage stall every request — including `/readyz` — for half a minute.
#[derive(Clone, Debug)]
pub struct PoolConfig {
    /// Maximum connections. Default 5.
    pub max_connections: u32,
    /// How long `acquire` waits for a connection before failing. Default 2 seconds.
    pub acquire_timeout: Duration,
    /// How long an idle connection stays open. `None` keeps sqlx's default.
    pub idle_timeout: Option<Duration>,
}

impl Default for PoolConfig {
    fn default() -> Self {
        Self {
            max_connections: 5,
            acquire_timeout: Duration::from_secs(2),
            idle_timeout: Some(Duration::from_secs(10 * 60)),
        }
    }
}

/// Embedded migrations (`crates/triad-store-postgres/migrations`).
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

type ProjectionLocks = std::sync::Arc<
    std::sync::Mutex<
        std::collections::HashMap<(String, u32), (String, sqlx::pool::PoolConnection<Postgres>)>,
    >,
>;

/// A [`Store`] backed by a PostgreSQL connection pool.
#[derive(Clone)]
pub struct PostgresStore {
    pool: PgPool,
    /// Started on the first call to [`Store::changes`]: one `LISTEN` connection per store.
    changes: std::sync::Arc<std::sync::OnceLock<std::sync::Arc<tokio::sync::watch::Sender<u64>>>>,
    /// Missing log positions this process has noticed, and the transaction id taken the first
    /// time each one was seen.
    ///
    /// Not stored in the database. After a restart the map is empty; the next [`Store::read_all`]
    /// from the caller's checkpoint (the last position it consumed) finds the same holes again.
    /// A note is removed only when that position is read, skipped, or filled. One reader's
    /// cursor does not delete a note another reader is still using.
    gaps: std::sync::Arc<Mutex<HashMap<u64, OpenGap>>>,
    /// `true` once the background task that wakes readers of a closing hole is running.
    gap_watch: std::sync::Arc<AtomicBool>,
    /// Wakes [`Self::gap_watch`] after it has parked because the map was empty.
    gap_notify: std::sync::Arc<tokio::sync::Notify>,
    /// Session advisory locks held for projection runners. The connection stays out of the pool
    /// until the runner releases it, so the lock dies with the process.
    pub(crate) projection_locks: ProjectionLocks,
}

/// One missing log position, and a fresh transaction id taken when it was first seen.
struct OpenGap {
    xid: String,
    noted_at: Instant,
    /// A warning was already logged for a long wait on this hole.
    warned: bool,
}

fn backend(error: impl std::fmt::Display) -> StoreError {
    StoreError::Backend(error.to_string())
}

/// A unique violation on the key that guards optimistic concurrency: the stream version of
/// `triad_events` or the row of `triad_states`. Any other unique violation (an event id, an
/// idempotency key) is not a version conflict and must not be reported as one.
fn is_version_conflict(error: &sqlx::Error) -> bool {
    error.as_database_error().is_some_and(|db| {
        db.code().is_some_and(|code| code == "23505")
            && db
                .constraint()
                .is_some_and(|name| name == "triad_events_pkey" || name == "triad_states_pkey")
    })
}

fn to_i64(version: u64) -> Result<i64, StoreError> {
    i64::try_from(version).map_err(backend)
}

fn to_u64(version: i64) -> Result<u64, StoreError> {
    u64::try_from(version).map_err(backend)
}

impl PostgresStore {
    /// Connects with [`PoolConfig::default`]: 5 connections and a 2-second acquire timeout.
    /// `url` is a libpq-style URL; for RDS use `sslmode=verify-full` (see `docs/infra.md`).
    ///
    /// # Errors
    /// Connection or TLS failures.
    pub async fn connect(url: &str) -> Result<Self, StoreError> {
        Self::connect_with(url, PoolConfig::default()).await
    }

    /// Connects with an explicit pool configuration. For options this struct does not cover,
    /// build a [`PgPool`] and use [`from_pool`](Self::from_pool).
    ///
    /// # Errors
    /// Invalid URL, connection or TLS failures.
    pub async fn connect_with(url: &str, config: PoolConfig) -> Result<Self, StoreError> {
        Self::connect_configured(url, None, config).await
    }

    /// Like [`connect`](Self::connect), but sets the password separately (e.g. injected from
    /// AWS Secrets Manager as `DATABASE_PASSWORD`), so it never has to be URL-encoded or stored
    /// inside the URL. `None` behaves like `connect`. The pool uses [`PoolConfig::default`].
    ///
    /// # Errors
    /// Invalid URL, connection or TLS failures.
    pub async fn connect_with_password(
        url: &str,
        password: Option<&str>,
    ) -> Result<Self, StoreError> {
        Self::connect_configured(url, password, PoolConfig::default()).await
    }

    /// Password and pool configuration together.
    ///
    /// # Errors
    /// Invalid URL, connection or TLS failures.
    pub async fn connect_configured(
        url: &str,
        password: Option<&str>,
        config: PoolConfig,
    ) -> Result<Self, StoreError> {
        let mut options: PgConnectOptions = url.parse().map_err(backend)?;
        if let Some(password) = password {
            options = options.password(password);
        }
        let mut pool = PgPoolOptions::new()
            .max_connections(config.max_connections)
            .acquire_timeout(config.acquire_timeout);
        if let Some(idle) = config.idle_timeout {
            pool = pool.idle_timeout(idle);
        }
        let pool = pool.connect_with(options).await.map_err(backend)?;
        Ok(Self::from_pool(pool))
    }

    /// Wraps an existing pool.
    pub fn from_pool(pool: PgPool) -> Self {
        Self {
            pool,
            changes: std::sync::Arc::default(),
            gaps: std::sync::Arc::default(),
            gap_watch: std::sync::Arc::default(),
            gap_notify: std::sync::Arc::default(),
            projection_locks: std::sync::Arc::default(),
        }
    }

    /// Starts the `LISTEN triad_log` task if it is not running yet. Needs a Tokio runtime.
    fn listen(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        if let Some(sender) = self.changes.get() {
            return Some(sender.subscribe());
        }
        let handle = tokio::runtime::Handle::try_current().ok()?;
        let sender = self.changes.get_or_init(|| {
            let sender = std::sync::Arc::new(tokio::sync::watch::channel(0).0);
            handle.spawn(listen_loop(
                self.pool.clone(),
                std::sync::Arc::downgrade(&sender),
            ));
            sender
        });
        Some(sender.subscribe())
    }

    /// Applies the embedded migrations to [`MIGRATION_TABLE`] (idempotent).
    ///
    /// Safe to call on every start, including when the application has its own sqlx migrations
    /// in `_sqlx_migrations`, and including a database that was migrated by triad-rs 0.1.0
    /// (those rows stay in `_sqlx_migrations`; this method records its own history and re-runs
    /// the idempotent SQL). Concurrent callers take a session advisory lock on one connection.
    /// A checksum mismatch or a triad version this crate does not contain is an error that names
    /// `triad_schema_migrations` rather than sqlx's default table.
    ///
    /// # Errors
    /// Migration failures.
    pub async fn migrate(&self) -> Result<(), StoreError> {
        let mut conn = self.pool.acquire().await.map_err(backend)?;
        sqlx::query("SELECT pg_advisory_lock($1)")
            .bind(MIGRATE_LOCK)
            .execute(&mut *conn)
            .await
            .map_err(backend)?;
        let applied = apply_migrations(&mut conn).await;
        let unlocked = sqlx::query("SELECT pg_advisory_unlock($1)")
            .bind(MIGRATE_LOCK)
            .execute(&mut *conn)
            .await
            .map(|_| ())
            .map_err(backend);
        match (applied, unlocked) {
            (Ok(()), Ok(())) => Ok(()),
            (Err(err), _) => Err(err),
            (Ok(()), Err(err)) => Err(err),
        }
    }
}

async fn apply_migrations(conn: &mut sqlx::PgConnection) -> Result<(), StoreError> {
    sqlx::query(&format!(
        "CREATE TABLE IF NOT EXISTS {MIGRATION_TABLE} (
            version BIGINT PRIMARY KEY,
            description TEXT NOT NULL,
            installed_on TIMESTAMPTZ NOT NULL DEFAULT now(),
            success BOOLEAN NOT NULL,
            checksum BYTEA NOT NULL,
            execution_time BIGINT NOT NULL
        )"
    ))
    .execute(&mut *conn)
    .await
    .map_err(backend)?;

    let rows = sqlx::query(&format!(
        "SELECT version, checksum FROM {MIGRATION_TABLE} WHERE success ORDER BY version"
    ))
    .fetch_all(&mut *conn)
    .await
    .map_err(backend)?;
    let mut applied: Vec<(i64, Vec<u8>)> = Vec::new();
    for row in rows {
        applied.push((
            row.try_get("version").map_err(backend)?,
            row.try_get("checksum").map_err(backend)?,
        ));
    }

    let migrations: Vec<&sqlx::migrate::Migration> = MIGRATOR
        .iter()
        .filter(|migration| {
            migration.migration_type != sqlx::migrate::MigrationType::ReversibleDown
        })
        .collect();
    for (version, _) in &applied {
        if !migrations
            .iter()
            .any(|migration| migration.version == *version)
        {
            return Err(StoreError::Backend(format!(
                "triad-store-postgres found version {version} in {MIGRATION_TABLE}, which this crate does not contain. \
                     That table belongs to triad, not to your application's `_sqlx_migrations`"
            )));
        }
    }

    for migration in migrations {
        if let Some((_, checksum)) = applied
            .iter()
            .find(|(version, _)| *version == migration.version)
        {
            if checksum.as_slice() != migration.checksum.as_ref() {
                return Err(StoreError::Backend(format!(
                    "triad migration {} ({}) in {MIGRATION_TABLE} was applied with a different checksum. \
                         Refuse to continue; the application's own migrations live in `_sqlx_migrations`",
                    migration.version, migration.description
                )));
            }
            continue;
        }
        let started = Instant::now();
        let mut tx = conn.begin().await.map_err(backend)?;
        sqlx::raw_sql(migration.sql.as_ref())
            .execute(&mut *tx)
            .await
            .map_err(|err| {
                backend(format!(
                    "triad migration {} ({}): {err}",
                    migration.version, migration.description
                ))
            })?;
        let elapsed = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
        sqlx::query(&format!(
                "INSERT INTO {MIGRATION_TABLE} (version, description, success, checksum, execution_time) \
                 VALUES ($1, $2, true, $3, $4)"
            ))
            .bind(migration.version)
            .bind(migration.description.as_ref())
            .bind(migration.checksum.as_ref())
            .bind(elapsed)
            .execute(&mut *tx)
            .await
            .map_err(backend)?;
        tx.commit().await.map_err(backend)?;
    }
    Ok(())
}

impl PostgresStore {
    /// A poisoned lock still holds the notes. Dropping them would hide a hole.
    fn gap_lock(&self) -> std::sync::MutexGuard<'_, HashMap<u64, OpenGap>> {
        self.gaps.lock().unwrap_or_else(|err| err.into_inner())
    }

    fn waiting_position_inner(&self) -> Option<u64> {
        self.gap_lock().keys().copied().min()
    }

    fn gap_wait_inner(&self) -> Option<(u64, Duration)> {
        let guard = self.gap_lock();
        let position = guard.keys().copied().min()?;
        let waited = guard.get(&position)?.noted_at.elapsed();
        Some((position, waited))
    }

    /// A transaction id newer than every transaction running now, as text.
    ///
    /// Noting `pg_current_snapshot()` is not enough. On PostgreSQL 16 the snapshot taken while
    /// a hole is open is `xmin:xmin:` with an empty xip list. `xmin` is the oldest still-open
    /// transaction, so `pg_snapshot_xmin(now) >= pg_snapshot_xmax(noted)` is already true while
    /// that holder is open, not only when a newer id was left out of the list. A holder is often
    /// newer anyway: ids are taken at a transaction's first write and log positions at its last.
    /// `pg_current_xact_id()` in its own one-statement transaction assigns a fresh id, which is
    /// newer than every id already handed out. Readers wait until `xmin` is past that id.
    async fn current_xid(&self) -> Result<String, StoreError> {
        let fence: String = sqlx::query_scalar("SELECT pg_current_xact_id()::text")
            .fetch_one(&self.pool)
            .await
            .map_err(backend)?;
        Ok(fence)
    }

    /// Every transaction that was running when the hole was first seen has finished.
    ///
    /// `noted` is the fresh id from [`Self::current_xid`]. That id has finished. Once the
    /// oldest open transaction (`xmin`) is newer than `noted`, every transaction that could
    /// hold the hole is done. The comparison stays false while the holder is still open.
    async fn xid_is_closed(&self, noted: &str) -> Result<bool, StoreError> {
        let closed: bool =
            sqlx::query_scalar("SELECT pg_snapshot_xmin(pg_current_snapshot()) > $1::xid8")
                .bind(noted)
                .fetch_one(&self.pool)
                .await
                .map_err(backend)?;
        Ok(closed)
    }

    async fn fetch_position(&self, position: u64) -> Result<Option<LogRecord>, StoreError> {
        let row = sqlx::query(&format!(
            "SELECT {LOG_SELECT} FROM triad_log WHERE position = $1"
        ))
        .bind(to_i64(position)?)
        .fetch_optional(&self.pool)
        .await
        .map_err(backend)?;
        row.as_ref().map(log_record_from_row).transpose()
    }

    /// Notes `position` the first time it is missing, and skips it only once the noted
    /// transaction id is closed and a re-read still does not find the row.
    ///
    /// The re-read matters: the row can commit after the page was read and before the
    /// id was taken. Skipping on the page alone would lose that event.
    async fn consider_gap(&self, position: u64) -> Result<GapDecision, StoreError> {
        let noted = {
            let guard = self.gap_lock();
            guard.get(&position).map(|gap| gap.xid.clone())
        };
        let noted = if let Some(noted) = noted {
            noted
        } else {
            let xid = self.current_xid().await?;
            let mut guard = self.gap_lock();
            guard.entry(position).or_insert(OpenGap {
                xid,
                noted_at: Instant::now(),
                warned: false,
            });
            let noted = guard
                .get(&position)
                .map(|gap| gap.xid.clone())
                .ok_or_else(|| {
                    StoreError::Backend("gap list lost a position just inserted".into())
                })?;
            drop(guard);
            // A rollback does not NOTIFY. This task wakes `Store::changes` once the hole
            // can be skipped or the row has appeared, so a reader is not stuck until the
            // next 30 second poll.
            self.ensure_gap_watcher();
            noted
        };
        self.warn_if_waiting_long(position);
        if !self.xid_is_closed(&noted).await? {
            return Ok(GapDecision::Wait);
        }
        if let Some(record) = self.fetch_position(position).await? {
            self.gap_lock().remove(&position);
            return Ok(GapDecision::Filled(Box::new(record)));
        }
        self.gap_lock().remove(&position);
        Ok(GapDecision::Skip)
    }

    fn warn_if_waiting_long(&self, position: u64) {
        let mut guard = self.gap_lock();
        let Some(gap) = guard.get_mut(&position) else {
            return;
        };
        let waited = gap.noted_at.elapsed();
        if gap.warned || waited < Duration::from_secs(10) {
            return;
        }
        gap.warned = true;
        tracing::warn!(
            position,
            waited_ms = waited.as_millis() as u64,
            "log reader is still waiting at a gap; an open transaction can fill it"
        );
    }

    fn ensure_gap_watcher(&self) {
        if self.gap_watch.swap(true, Ordering::AcqRel) {
            self.gap_notify.notify_one();
            return;
        }
        let store = self.clone();
        tokio::spawn(async move {
            loop {
                if store.gap_lock().is_empty() {
                    store.gap_notify.notified().await;
                    continue;
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
                if store.a_gap_can_move().await {
                    store.wake_changes();
                }
            }
        });
    }

    /// A noted hole is closed, or its row is now visible. Either way a waiting reader should look again.
    async fn a_gap_can_move(&self) -> bool {
        let notes: Vec<(u64, String)> = self
            .gap_lock()
            .iter()
            .map(|(position, gap)| (*position, gap.xid.clone()))
            .collect();
        for (position, xid) in notes {
            self.warn_if_waiting_long(position);
            if self.xid_is_closed(&xid).await.unwrap_or(false) {
                return true;
            }
            if self.fetch_position(position).await.ok().flatten().is_some() {
                return true;
            }
        }
        false
    }

    fn wake_changes(&self) {
        let Some(sender) = self.changes.get() else {
            return;
        };
        let next = sender.borrow().wrapping_add(1);
        sender.send_replace(next);
    }

    /// Deletes outbox rows that were published more than `older_than` ago, and returns how many.
    ///
    /// Published rows are never needed again by [`Store::pending_outbox`]; without pruning the
    /// table grows forever. Run it from a periodic job (for example hourly with
    /// `Duration::from_secs(24 * 3600)`). The global log (`triad_log`) is not touched: it is the
    /// history that projections read.
    ///
    /// # Errors
    /// Database failures.
    pub async fn prune_published_outbox(&self, older_than: Duration) -> Result<u64, StoreError> {
        let seconds = i64::try_from(older_than.as_secs()).map_err(backend)?;
        sqlx::query(
            "DELETE FROM triad_outbox \
             WHERE published_at IS NOT NULL \
               AND published_at < now() - $1 * interval '1 second'",
        )
        .bind(seconds)
        .execute(&self.pool)
        .await
        .map(|done| done.rows_affected())
        .map_err(backend)
    }

    /// `SELECT 1`, for readiness checks.
    ///
    /// # Errors
    /// When the database is unreachable.
    pub async fn ping(&self) -> Result<(), StoreError> {
        sqlx::query("SELECT 1")
            .execute(&self.pool)
            .await
            .map(|_| ())
            .map_err(backend)
    }

    /// The underlying pool.
    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// Marks every unpublished outbox claim as already expired. For tests of lease
    /// recovery and of `mark_published` (a live claim would hide an unmarked row).
    ///
    /// # Errors
    /// Database failures.
    #[doc(hidden)]
    pub async fn expire_outbox_claims(&self) -> Result<(), StoreError> {
        sqlx::query(
            "UPDATE triad_outbox SET claimed_until = now() - interval '1 second' \
             WHERE published_at IS NULL AND claimed_until IS NOT NULL",
        )
        .execute(&self.pool)
        .await
        .map_err(backend)?;
        Ok(())
    }

    /// Whether `mark_published` has set `published_at` for this outbox id.
    ///
    /// # Errors
    /// Database failures, or the id is missing.
    #[doc(hidden)]
    pub async fn outbox_is_published(&self, id: i64) -> Result<bool, StoreError> {
        sqlx::query_scalar("SELECT published_at IS NOT NULL FROM triad_outbox WHERE id = $1")
            .bind(id)
            .fetch_one(&self.pool)
            .await
            .map_err(backend)
    }
}

/// Column arrays for one batch of events, so a write is one `INSERT … SELECT FROM UNNEST`
/// per table instead of one statement per event.
struct EventColumns {
    versions: Vec<i64>,
    types: Vec<String>,
    payloads: Vec<Value>,
    schema_versions: Vec<i32>,
    ids: Vec<String>,
    actors: Vec<Option<String>>,
    tenants: Vec<Option<String>>,
    correlations: Vec<Option<String>>,
    causations: Vec<Option<String>>,
}

impl EventColumns {
    /// `versions[i]` and a fresh event id belong to `events[i]`.
    fn new(events: &[EventWrite], versions: &[u64]) -> Result<Self, StoreError> {
        let mut columns = Self {
            versions: Vec::with_capacity(events.len()),
            types: Vec::with_capacity(events.len()),
            payloads: Vec::with_capacity(events.len()),
            schema_versions: Vec::with_capacity(events.len()),
            ids: Vec::with_capacity(events.len()),
            actors: Vec::with_capacity(events.len()),
            tenants: Vec::with_capacity(events.len()),
            correlations: Vec::with_capacity(events.len()),
            causations: Vec::with_capacity(events.len()),
        };
        for (event, &version) in events.iter().zip(versions) {
            columns.versions.push(to_i64(version)?);
            columns.types.push(event.event_type.clone());
            columns.payloads.push(event.payload.clone());
            columns
                .schema_versions
                .push(i32::try_from(event.schema_version).map_err(backend)?);
            columns.ids.push(new_event_id());
            columns.actors.push(event.meta.actor.clone());
            columns.tenants.push(event.meta.tenant.clone());
            columns.correlations.push(event.meta.correlation_id.clone());
            columns.causations.push(event.meta.causation_id.clone());
        }
        Ok(columns)
    }

    fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
}

/// Appends a batch to an event stream in one statement.
///
/// The primary key `(aggregate, stream_id, version)` rejects a writer that is behind, and the
/// `EXISTS` guard rejects one that claims a version the stream never reached, so no separate
/// `SELECT MAX(version)` round trip is needed. Either case is [`StoreError::Conflict`].
async fn insert_stream_events(
    tx: &mut Transaction<'_, Postgres>,
    aggregate: &str,
    id: &str,
    expected_version: u64,
    columns: &EventColumns,
) -> Result<(), StoreError> {
    let conflict = StoreError::Conflict {
        expected: expected_version,
    };
    let inserted = sqlx::query(
        "INSERT INTO triad_events \
         (aggregate, stream_id, version, event_type, payload, schema_version, event_id, \
          actor, tenant, correlation_id, causation_id) \
         SELECT $1, $2, u.version, u.event_type, u.payload, u.schema_version, u.event_id, \
                u.actor, u.tenant, u.correlation_id, u.causation_id \
         FROM UNNEST($4::bigint[], $5::text[], $6::jsonb[], $7::int[], $8::text[], \
                     $9::text[], $10::text[], $11::text[], $12::text[]) \
              AS u(version, event_type, payload, schema_version, event_id, \
                   actor, tenant, correlation_id, causation_id) \
         WHERE $3 = 0 OR EXISTS ( \
             SELECT 1 FROM triad_events \
             WHERE aggregate = $1 AND stream_id = $2 AND version = $3)",
    )
    .bind(aggregate)
    .bind(id)
    .bind(to_i64(expected_version)?)
    .bind(&columns.versions)
    .bind(&columns.types)
    .bind(&columns.payloads)
    .bind(&columns.schema_versions)
    .bind(&columns.ids)
    .bind(&columns.actors)
    .bind(&columns.tenants)
    .bind(&columns.correlations)
    .bind(&columns.causations)
    .execute(&mut **tx)
    .await;
    match inserted {
        Ok(done) if done.rows_affected() == columns.ids.len() as u64 => Ok(()),
        Ok(_) => Err(conflict),
        Err(error) if is_version_conflict(&error) => Err(conflict),
        Err(error) => Err(backend(error)),
    }
}

/// Forwards `NOTIFY triad_log` (sent by a trigger, migration 6) to `sender` until every
/// receiver is gone. Reconnects after a lost connection and wakes readers then, since
/// notifications sent while disconnected are lost.
async fn listen_loop(pool: PgPool, sender: std::sync::Weak<tokio::sync::watch::Sender<u64>>) {
    use sqlx::postgres::PgListener;
    let mut wakes: u64 = 0;
    // Returns false once the store (and with it the sender) is gone.
    let mut wake = || match sender.upgrade() {
        Some(sender) => {
            wakes = wakes.wrapping_add(1);
            sender.send_replace(wakes);
            true
        }
        None => false,
    };
    loop {
        let connected = async {
            let mut listener = PgListener::connect_with(&pool).await?;
            listener.listen("triad_log").await?;
            Ok::<_, sqlx::Error>(listener)
        }
        .await;
        match connected {
            Ok(mut listener) => {
                // Anything committed while we were not listening is caught up by read_all.
                if !wake() {
                    return;
                }
                loop {
                    match tokio::time::timeout(Duration::from_secs(30), listener.try_recv()).await {
                        // A notification, or a dropped connection that sqlx re-establishes on
                        // the next call (notifications in between are lost, so wake anyway).
                        Ok(Ok(_)) => {
                            if !wake() {
                                return;
                            }
                        }
                        Ok(Err(error)) => {
                            tracing::warn!(%error, "LISTEN triad_log failed; reconnecting");
                            break;
                        }
                        Err(_) => {
                            if sender.strong_count() == 0 {
                                return;
                            }
                        }
                    }
                }
            }
            Err(error) => tracing::warn!(%error, "cannot LISTEN triad_log; retrying in 1s"),
        }
        if sender.strong_count() == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// Writes the global-log rows and the outbox rows, then commits.
///
/// This is the last step of every write. Positions come from a sequence, so a lower number can
/// commit after a higher one. Readers handle that in [`Store::read_all`]; writers do
/// not take a global lock. Outbox rows point at their log row (`log_position`) instead of
/// storing the payload a third time.
///
/// The skip check is safe only if this transaction already has an id before `nextval` draws
/// `triad_log.position`. [`pg_current_xact_id`](https://www.postgresql.org/docs/current/functions-info.html)
/// assigns that id. A later transaction can then commit a higher position and still be newer
/// than this one, so a reader who looks after that commit still sees this transaction as older
/// than the noted transaction id. Any other insert into `triad_log` must do the same before it
/// takes a position.
async fn deliver_and_commit(
    mut tx: Transaction<'_, Postgres>,
    aggregate: &str,
    id: &str,
    columns: &EventColumns,
    expected_version: u64,
) -> Result<(), StoreError> {
    if !columns.is_empty() {
        sqlx::query("SELECT pg_current_xact_id()")
            .execute(&mut *tx)
            .await
            .map_err(backend)?;
        // One round trip for the log rows and the outbox rows that point at them.
        sqlx::query(
            "WITH logged AS ( \
               INSERT INTO triad_log \
               (event_id, aggregate, stream_id, stream_version, schema_version, event_type, \
                payload, actor, tenant, correlation_id, causation_id) \
               SELECT u.event_id, $1, $2, u.version, u.schema_version, u.event_type, u.payload, \
                      u.actor, u.tenant, u.correlation_id, u.causation_id \
               FROM UNNEST($3::bigint[], $4::text[], $5::jsonb[], $6::int[], $7::text[], \
                           $8::text[], $9::text[], $10::text[], $11::text[]) \
                    WITH ORDINALITY \
                    AS u(version, event_type, payload, schema_version, event_id, \
                         actor, tenant, correlation_id, causation_id, ord) \
               ORDER BY u.ord \
               RETURNING position, stream_version, event_type) \
             INSERT INTO triad_outbox (aggregate, stream_id, version, event_type, log_position) \
             SELECT $1, $2, stream_version, event_type, position FROM logged ORDER BY position",
        )
        .bind(aggregate)
        .bind(id)
        .bind(&columns.versions)
        .bind(&columns.types)
        .bind(&columns.payloads)
        .bind(&columns.schema_versions)
        .bind(&columns.ids)
        .bind(&columns.actors)
        .bind(&columns.tenants)
        .bind(&columns.correlations)
        .bind(&columns.causations)
        .execute(&mut *tx)
        .await
        .map_err(backend)?;
    }
    tx.commit().await.map_err(|error| {
        if is_version_conflict(&error) {
            StoreError::Conflict {
                expected: expected_version,
            }
        } else {
            backend(error)
        }
    })
}

fn log_record_from_row(row: &sqlx::postgres::PgRow) -> Result<LogRecord, StoreError> {
    let schema_version: i32 = row.try_get("schema_version").map_err(backend)?;
    Ok(LogRecord {
        position: to_u64(row.try_get("position").map_err(backend)?)?,
        event_id: row.try_get("event_id").map_err(backend)?,
        aggregate: row.try_get("aggregate").map_err(backend)?,
        stream_id: row.try_get("stream_id").map_err(backend)?,
        stream_version: to_u64(row.try_get("stream_version").map_err(backend)?)?,
        schema_version: u32::try_from(schema_version).map_err(backend)?,
        event_type: row.try_get("event_type").map_err(backend)?,
        payload: row.try_get("payload").map_err(backend)?,
        meta: row_meta(row)?,
        recorded_at_ms: row.try_get("recorded_at_ms").map_err(backend)?,
    })
}

/// What to do with one missing log position.
enum GapDecision {
    /// A transaction that was running when the hole was first seen might still fill it.
    Wait,
    /// Every such transaction has finished and the position is still empty.
    Skip,
    /// The page missed it, but a re-read found the committed row.
    Filled(Box<LogRecord>),
}

fn row_meta(row: &sqlx::postgres::PgRow) -> Result<EventMeta, StoreError> {
    Ok(EventMeta {
        actor: row.try_get("actor").map_err(backend)?,
        tenant: row.try_get("tenant").map_err(backend)?,
        correlation_id: row.try_get("correlation_id").map_err(backend)?,
        causation_id: row.try_get("causation_id").map_err(backend)?,
    })
}

impl Store for PostgresStore {
    fn changes(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        self.listen()
    }

    async fn load_events(&self, aggregate: &str, id: &str) -> Result<Vec<StoredEvent>, StoreError> {
        Ok(self
            .load_enriched(aggregate, id)
            .await?
            .into_iter()
            .map(|event| StoredEvent {
                version: event.version,
                event_type: event.event_type,
                payload: event.payload,
            })
            .collect())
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
        let row = sqlx::query(
            "SELECT version, state FROM triad_states WHERE aggregate = $1 AND stream_id = $2",
        )
        .bind(aggregate)
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(backend)?;
        row.map(|row| {
            Ok((
                to_u64(row.try_get("version").map_err(backend)?)?,
                row.try_get("state").map_err(backend)?,
            ))
        })
        .transpose()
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

    async fn append_writes(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        events: &[EventWrite],
    ) -> Result<u64, StoreError> {
        applied_version(
            commit_appends(&self.pool, aggregate, id, expected_version, events, None).await?,
        )
    }

    async fn append_idempotent(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        events: &[EventWrite],
        idempotency: &triad_runtime::IdempotencyWrite,
    ) -> Result<triad_runtime::ApplyOutcome, StoreError> {
        commit_appends(
            &self.pool,
            aggregate,
            id,
            expected_version,
            events,
            Some(idempotency),
        )
        .await
    }

    async fn save_state_writes(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        state: &Value,
        events: &[EventWrite],
    ) -> Result<u64, StoreError> {
        let version = expected_version + 1;
        let mut tx = self.pool.begin().await.map_err(backend)?;
        if write_state(&mut tx, aggregate, id, expected_version, version, state).await? != 1 {
            return Err(StoreError::Conflict {
                expected: expected_version,
            });
        }
        let columns = EventColumns::new(events, &vec![version; events.len()])?;
        deliver_and_commit(tx, aggregate, id, &columns, expected_version).await?;
        Ok(version)
    }

    async fn load_enriched(
        &self,
        aggregate: &str,
        id: &str,
    ) -> Result<Vec<EnrichedEvent>, StoreError> {
        self.load_enriched_after(aggregate, id, 0).await
    }

    async fn load_enriched_after(
        &self,
        aggregate: &str,
        id: &str,
        after_version: u64,
    ) -> Result<Vec<EnrichedEvent>, StoreError> {
        let rows = sqlx::query(
            "SELECT version, event_type, payload, schema_version, event_id, actor, tenant, \
             correlation_id, causation_id FROM triad_events \
             WHERE aggregate = $1 AND stream_id = $2 AND version > $3 ORDER BY version",
        )
        .bind(aggregate)
        .bind(id)
        .bind(to_i64(after_version)?)
        .fetch_all(&self.pool)
        .await
        .map_err(backend)?;
        rows.into_iter()
            .map(|row| {
                let schema_version: i32 = row.try_get("schema_version").map_err(backend)?;
                Ok(EnrichedEvent {
                    version: to_u64(row.try_get("version").map_err(backend)?)?,
                    event_type: row.try_get("event_type").map_err(backend)?,
                    payload: row.try_get("payload").map_err(backend)?,
                    schema_version: u32::try_from(schema_version).map_err(backend)?,
                    event_id: row.try_get("event_id").map_err(backend)?,
                    meta: row_meta(&row)?,
                })
            })
            .collect()
    }

    async fn read_all(
        &self,
        after_position: u64,
        limit: u32,
    ) -> Result<Vec<LogRecord>, StoreError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        // An empty or short page is not "caught up" while [`Store::waiting_position`] is
        // `Some`: committed rows may sit past the hole. Callers that stop on an empty page
        // (a projection runner, an inline fold, an on-request read of the whole log) must
        // retry until the hole closes. A rollback does not notify; the gap watcher does.
        let rows = sqlx::query(&format!(
            "SELECT {LOG_SELECT} FROM triad_log WHERE position > $1 ORDER BY position LIMIT $2"
        ))
        .bind(to_i64(after_position)?)
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await
        .map_err(backend)?;
        let rows = rows
            .iter()
            .map(log_record_from_row)
            .collect::<Result<Vec<_>, _>>()?;

        let mut out = Vec::with_capacity(rows.len());
        let mut expected = after_position.saturating_add(1);
        let mut index = 0;
        while out.len() < limit as usize {
            if index >= rows.len() {
                break;
            }
            let position = rows[index].position;
            if position < expected {
                index += 1;
                continue;
            }
            if position == expected {
                // The hole closed, or it was never one. Drop a note so the dashboard
                // does not keep saying we are waiting.
                self.gap_lock().remove(&position);
                out.push(rows[index].clone());
                expected = expected.saturating_add(1);
                index += 1;
                continue;
            }
            // `position > expected`: `expected` was never committed, or its transaction is
            // still open. A later row exists, so this is a hole rather than the end of the log.
            match self.consider_gap(expected).await? {
                GapDecision::Wait => break,
                GapDecision::Skip => expected = expected.saturating_add(1),
                GapDecision::Filled(record) => {
                    out.push(*record);
                    expected = expected.saturating_add(1);
                }
            }
        }
        Ok(out)
    }

    async fn stream_version(&self, aggregate: &str, id: &str) -> Result<u64, StoreError> {
        self.one_stream_version(aggregate, id).await
    }

    async fn list_streams(
        &self,
        query: &triad_runtime::StreamQuery,
    ) -> Result<Vec<triad_runtime::StreamSummary>, StoreError> {
        self.streams_page(query).await
    }

    async fn read_filtered(
        &self,
        filter: &triad_runtime::LogFilter,
    ) -> Result<Vec<LogRecord>, StoreError> {
        self.log_page(filter).await
    }

    async fn log_histogram(
        &self,
        filter: &triad_runtime::LogFilter,
        buckets: u32,
    ) -> Result<triad_runtime::LogHistogram, StoreError> {
        self.log_time_histogram(filter, buckets).await
    }

    async fn log_facets(&self) -> Result<triad_runtime::LogFacets, StoreError> {
        self.log_facet_values().await
    }

    fn waiting_position(&self) -> Option<u64> {
        self.waiting_position_inner()
    }

    fn gap_wait(&self) -> Option<(u64, std::time::Duration)> {
        self.gap_wait_inner()
    }

    async fn read_checkpoint(&self, name: &str) -> Result<u64, StoreError> {
        let position: Option<i64> =
            sqlx::query_scalar("SELECT position FROM triad_checkpoints WHERE name = $1")
                .bind(name)
                .fetch_optional(&self.pool)
                .await
                .map_err(backend)?;
        position
            .map(to_u64)
            .transpose()
            .map(|value| value.unwrap_or(0))
    }

    async fn write_checkpoint(&self, name: &str, position: u64) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO triad_checkpoints (name, position) VALUES ($1, $2) \
             ON CONFLICT (name) DO UPDATE SET position = EXCLUDED.position, updated_at = now()",
        )
        .bind(name)
        .bind(to_i64(position)?)
        .execute(&self.pool)
        .await
        .map(|_| ())
        .map_err(backend)
    }

    async fn log_head(&self) -> Result<u64, StoreError> {
        let head: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(position), 0) FROM triad_log")
            .fetch_one(&self.pool)
            .await
            .map_err(backend)?;
        to_u64(head)
    }

    async fn lookup_idempotency(
        &self,
        aggregate: &str,
        id: &str,
        key: &str,
    ) -> Result<Option<triad_runtime::CachedCommand>, StoreError> {
        let row = sqlx::query(
            "SELECT fingerprint, version, events, state FROM triad_idempotency \
             WHERE aggregate = $1 AND stream_id = $2 AND idem_key = $3",
        )
        .bind(aggregate)
        .bind(id)
        .bind(key)
        .fetch_optional(&self.pool)
        .await
        .map_err(backend)?;
        row.map(|row| cached_from_row(&row, key)).transpose()
    }

    async fn remember_idempotency(
        &self,
        aggregate: &str,
        id: &str,
        cached: &triad_runtime::CachedCommand,
    ) -> Result<triad_runtime::ApplyOutcome, StoreError> {
        let write = triad_runtime::IdempotencyWrite {
            key: cached.key.clone(),
            fingerprint: cached.fingerprint.clone(),
            events: cached.events.clone(),
            state: cached.state.clone(),
        };
        let mut tx = self.pool.begin().await.map_err(backend)?;
        lock_command(&mut tx, aggregate, id, &cached.key).await?;
        if let Some(existing) = read_idempotency(&mut tx, aggregate, id, Some(&write)).await? {
            return Ok(existing);
        }
        if let Err(error) = insert_idempotency(&mut tx, aggregate, id, &write, cached.version).await
        {
            if is_race(&error) {
                return finish_idempotency_race(&self.pool, aggregate, id, &write).await;
            }
            return Err(error);
        }
        tx.commit().await.map_err(backend)?;
        Ok(triad_runtime::ApplyOutcome::Applied {
            version: cached.version,
        })
    }

    async fn save_state_idempotent(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        state: &Value,
        events: &[EventWrite],
        idempotency: &triad_runtime::IdempotencyWrite,
    ) -> Result<triad_runtime::ApplyOutcome, StoreError> {
        let mut tx = self.pool.begin().await.map_err(backend)?;
        lock_command(&mut tx, aggregate, id, &idempotency.key).await?;
        if let Some(existing) = read_idempotency(&mut tx, aggregate, id, Some(idempotency)).await? {
            return Ok(existing);
        }
        let version = expected_version + 1;
        let affected =
            write_state(&mut tx, aggregate, id, expected_version, version, state).await?;
        if affected != 1 {
            return Err(StoreError::Conflict {
                expected: expected_version,
            });
        }
        if let Err(error) = insert_idempotency(&mut tx, aggregate, id, idempotency, version).await {
            if is_race(&error) {
                return finish_idempotency_race(&self.pool, aggregate, id, idempotency).await;
            }
            return Err(error);
        }
        let columns = EventColumns::new(events, &vec![version; events.len()])?;
        deliver_and_commit(tx, aggregate, id, &columns, expected_version).await?;
        Ok(triad_runtime::ApplyOutcome::Applied { version })
    }

    async fn schedule_timer(&self, timer: &triad_runtime::NewTimer) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO triad_timers (id, due_ms, aggregate, stream_id, command) \
             VALUES ($1, $2, $3, $4, $5) ON CONFLICT (id) DO NOTHING",
        )
        .bind(&timer.id)
        .bind(timer.due_ms)
        .bind(&timer.aggregate)
        .bind(&timer.stream_id)
        .bind(&timer.command)
        .execute(&self.pool)
        .await
        .map(|_| ())
        .map_err(backend)
    }

    async fn claim_due_timers(
        &self,
        now_ms: i64,
        lease_ms: i64,
        limit: u32,
    ) -> Result<Vec<triad_runtime::DueTimer>, StoreError> {
        let until = now_ms.saturating_add(lease_ms);
        let rows = sqlx::query(
            "UPDATE triad_timers SET claimed_until_ms = $1 \
             WHERE id IN ( \
               SELECT id FROM triad_timers \
               WHERE NOT completed AND due_ms <= $2 \
                 AND (claimed_until_ms IS NULL OR claimed_until_ms <= $2) \
               ORDER BY due_ms LIMIT $3 FOR UPDATE SKIP LOCKED) \
             RETURNING id, due_ms, aggregate, stream_id, command",
        )
        .bind(until)
        .bind(now_ms)
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await
        .map_err(backend)?;
        rows.into_iter()
            .map(|row| {
                Ok(triad_runtime::DueTimer {
                    id: row.try_get("id").map_err(backend)?,
                    due_ms: row.try_get("due_ms").map_err(backend)?,
                    aggregate: row.try_get("aggregate").map_err(backend)?,
                    stream_id: row.try_get("stream_id").map_err(backend)?,
                    command: row.try_get("command").map_err(backend)?,
                })
            })
            .collect()
    }

    async fn complete_timer(&self, id: &str) -> Result<(), StoreError> {
        sqlx::query("UPDATE triad_timers SET completed = true WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await
            .map(|_| ())
            .map_err(backend)
    }

    /// Claims up to `limit` pending rows for a 30-second lease (`FOR UPDATE SKIP LOCKED`), so
    /// concurrent relays never receive the same row at the same time.
    async fn pending_outbox(&self, limit: u32) -> Result<Vec<OutboxMessage>, StoreError> {
        // Rows written since migration 5 carry `log_position` instead of a payload copy.
        let rows = sqlx::query(
            "WITH claimed AS ( \
               UPDATE triad_outbox SET claimed_until = now() + interval '30 seconds' \
               WHERE id IN ( \
                 SELECT id FROM triad_outbox \
                 WHERE published_at IS NULL AND (claimed_until IS NULL OR claimed_until < now()) \
                 ORDER BY id LIMIT $1 FOR UPDATE SKIP LOCKED) \
               RETURNING id, aggregate, stream_id, version, event_type, payload, log_position) \
             SELECT c.id, c.aggregate, c.stream_id, c.version, c.event_type, \
                    COALESCE(c.payload, l.payload) AS payload \
             FROM claimed c LEFT JOIN triad_log l ON l.position = c.log_position",
        )
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await
        .map_err(backend)?;
        let mut messages = rows
            .into_iter()
            .map(|row| {
                Ok(OutboxMessage {
                    id: row.try_get("id").map_err(backend)?,
                    aggregate: row.try_get("aggregate").map_err(backend)?,
                    stream_id: row.try_get("stream_id").map_err(backend)?,
                    version: to_u64(row.try_get("version").map_err(backend)?)?,
                    event_type: row.try_get("event_type").map_err(backend)?,
                    payload: row.try_get("payload").map_err(backend)?,
                })
            })
            .collect::<Result<Vec<_>, StoreError>>()?;
        messages.sort_by_key(|m| m.id);
        Ok(messages)
    }

    async fn mark_published(&self, ids: &[i64]) -> Result<(), StoreError> {
        sqlx::query("UPDATE triad_outbox SET published_at = now() WHERE id = ANY($1)")
            .bind(ids)
            .execute(&self.pool)
            .await
            .map(|_| ())
            .map_err(backend)
    }

    fn projections_enabled(&self) -> bool {
        true
    }

    async fn projection_try_lock(
        &self,
        name: &str,
        version: u32,
        holder: &str,
    ) -> Result<bool, StoreError> {
        self.projection_try_lock(name, version, holder).await
    }

    async fn projection_unlock(
        &self,
        name: &str,
        version: u32,
        holder: &str,
    ) -> Result<(), StoreError> {
        self.projection_unlock(name, version, holder).await
    }

    async fn projection_metas(
        &self,
        name: &str,
    ) -> Result<Vec<triad_runtime::ProjectionMeta>, StoreError> {
        self.projection_metas(name).await
    }

    async fn projection_statuses(&self) -> Result<Vec<triad_runtime::ProjectionMeta>, StoreError> {
        self.projection_statuses().await
    }

    async fn projection_upsert_meta(
        &self,
        meta: &triad_runtime::ProjectionMeta,
    ) -> Result<(), StoreError> {
        self.projection_upsert_meta(meta).await
    }

    async fn projection_commit(
        &self,
        commit: &triad_runtime::ProjectionCommit,
    ) -> Result<bool, StoreError> {
        self.projection_commit(commit).await
    }

    async fn projection_row(
        &self,
        name: &str,
        version: u32,
        key: &str,
        table: Option<&str>,
    ) -> Result<Option<serde_json::Value>, StoreError> {
        self.projection_row(name, version, key, table).await
    }

    async fn projection_rows(
        &self,
        name: &str,
        version: u32,
        table: Option<&str>,
    ) -> Result<Vec<(String, serde_json::Value)>, StoreError> {
        self.projection_rows(name, version, table).await
    }

    async fn projection_rows_page(
        &self,
        query: &triad_runtime::ProjectionRowsQuery,
    ) -> Result<Vec<(String, serde_json::Value)>, StoreError> {
        self.projection_rows_page(query).await
    }

    async fn projection_aside(
        &self,
        name: &str,
        version: u32,
    ) -> Result<Vec<triad_runtime::AsideEvent>, StoreError> {
        self.projection_aside(name, version).await
    }

    async fn projection_prepare_table(
        &self,
        table: &str,
        columns: &[triad_core::ColumnDef],
        mode: triad_runtime::TableMigrate,
    ) -> Result<triad_runtime::PrepareOutcome, StoreError> {
        self.projection_prepare_table(table, columns, mode).await
    }

    async fn projection_reset(
        &self,
        name: &str,
        version: u32,
        table: Option<&str>,
        schema_hash: &str,
    ) -> Result<(), StoreError> {
        self.projection_reset(name, version, table, schema_hash)
            .await
    }
}

fn applied_version(outcome: triad_runtime::ApplyOutcome) -> Result<u64, StoreError> {
    match outcome {
        triad_runtime::ApplyOutcome::Applied { version } => Ok(version),
        triad_runtime::ApplyOutcome::Replayed(_) => {
            Err(StoreError::Backend("replay without a key".into()))
        }
    }
}

fn is_race(error: &StoreError) -> bool {
    matches!(error, StoreError::Backend(message) if message == "idempotency-race")
}

fn is_idempotency_violation(error: &sqlx::Error) -> bool {
    error
        .as_database_error()
        .and_then(|db| db.constraint())
        .is_some_and(|name| name.contains("triad_idempotency"))
}

fn cached_from_row(
    row: &sqlx::postgres::PgRow,
    key: &str,
) -> Result<triad_runtime::CachedCommand, StoreError> {
    Ok(triad_runtime::CachedCommand {
        key: key.to_owned(),
        fingerprint: row.try_get("fingerprint").map_err(backend)?,
        version: to_u64(row.try_get("version").map_err(backend)?)?,
        events: row.try_get("events").map_err(backend)?,
        state: row.try_get("state").map_err(backend)?,
    })
}

async fn read_idempotency(
    tx: &mut Transaction<'_, Postgres>,
    aggregate: &str,
    id: &str,
    idempotency: Option<&triad_runtime::IdempotencyWrite>,
) -> Result<Option<triad_runtime::ApplyOutcome>, StoreError> {
    let Some(idempotency) = idempotency else {
        return Ok(None);
    };
    let row = sqlx::query(
        "SELECT fingerprint, version, events, state FROM triad_idempotency \
         WHERE aggregate = $1 AND stream_id = $2 AND idem_key = $3",
    )
    .bind(aggregate)
    .bind(id)
    .bind(&idempotency.key)
    .fetch_optional(&mut **tx)
    .await
    .map_err(backend)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let cached = cached_from_row(&row, &idempotency.key)?;
    if cached.fingerprint != idempotency.fingerprint {
        return Err(StoreError::IdempotencyMismatch);
    }
    Ok(Some(triad_runtime::ApplyOutcome::Replayed(cached)))
}

/// Serializes two commits that share an idempotency key. The lock lasts until the transaction
/// ends, so the second caller sees the row the first one committed instead of appending again.
async fn lock_command(
    tx: &mut Transaction<'_, Postgres>,
    aggregate: &str,
    id: &str,
    key: &str,
) -> Result<(), StoreError> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!("{aggregate}/{id}/{key}"))
        .execute(&mut **tx)
        .await
        .map(|_| ())
        .map_err(backend)
}

async fn insert_idempotency(
    tx: &mut Transaction<'_, Postgres>,
    aggregate: &str,
    id: &str,
    idempotency: &triad_runtime::IdempotencyWrite,
    version: u64,
) -> Result<(), StoreError> {
    sqlx::query(
        "INSERT INTO triad_idempotency \
         (aggregate, stream_id, idem_key, fingerprint, version, events, state) \
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(aggregate)
    .bind(id)
    .bind(&idempotency.key)
    .bind(&idempotency.fingerprint)
    .bind(to_i64(version)?)
    .bind(&idempotency.events)
    .bind(&idempotency.state)
    .execute(&mut **tx)
    .await
    .map_err(|error| {
        if is_idempotency_violation(&error) {
            StoreError::Backend("idempotency-race".into())
        } else {
            backend(error)
        }
    })?;
    Ok(())
}

async fn finish_idempotency_race(
    pool: &sqlx::PgPool,
    aggregate: &str,
    id: &str,
    idempotency: &triad_runtime::IdempotencyWrite,
) -> Result<triad_runtime::ApplyOutcome, StoreError> {
    let mut tx = pool.begin().await.map_err(backend)?;
    read_idempotency(&mut tx, aggregate, id, Some(idempotency))
        .await?
        .ok_or_else(|| StoreError::Backend("idempotency key disappeared during a race".into()))
}

async fn write_state(
    tx: &mut Transaction<'_, Postgres>,
    aggregate: &str,
    id: &str,
    expected_version: u64,
    version: u64,
    state: &Value,
) -> Result<u64, StoreError> {
    let affected = if expected_version == 0 {
        match sqlx::query(
            "INSERT INTO triad_states (aggregate, stream_id, version, state) VALUES ($1, $2, 1, $3)",
        )
        .bind(aggregate)
        .bind(id)
        .bind(state)
        .execute(&mut **tx)
        .await
        {
            Ok(done) => done.rows_affected(),
            Err(error) if is_version_conflict(&error) => return Ok(0),
            Err(error) => return Err(backend(error)),
        }
    } else {
        sqlx::query(
            "UPDATE triad_states SET version = $4, state = $3, updated_at = now() \
             WHERE aggregate = $1 AND stream_id = $2 AND version = $5",
        )
        .bind(aggregate)
        .bind(id)
        .bind(state)
        .bind(to_i64(version)?)
        .bind(to_i64(expected_version)?)
        .execute(&mut **tx)
        .await
        .map_err(backend)?
        .rows_affected()
    };
    Ok(affected)
}

async fn commit_appends(
    pool: &sqlx::PgPool,
    aggregate: &str,
    id: &str,
    expected_version: u64,
    events: &[EventWrite],
    idempotency: Option<&triad_runtime::IdempotencyWrite>,
) -> Result<triad_runtime::ApplyOutcome, StoreError> {
    let mut tx = pool.begin().await.map_err(backend)?;
    if let Some(idem) = idempotency {
        lock_command(&mut tx, aggregate, id, &idem.key).await?;
    }
    if let Some(cached) = read_idempotency(&mut tx, aggregate, id, idempotency).await? {
        return Ok(cached);
    }
    let count = u64::try_from(events.len()).map_err(backend)?;
    let version = expected_version + count;
    if events.is_empty() {
        // Nothing to write: still report a stale or impossible expected version.
        let current: i64 = sqlx::query_scalar(
            "SELECT COALESCE(MAX(version), 0) FROM triad_events \
             WHERE aggregate = $1 AND stream_id = $2",
        )
        .bind(aggregate)
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .map_err(backend)?;
        if to_u64(current)? != expected_version {
            return Err(StoreError::Conflict {
                expected: expected_version,
            });
        }
    }
    let versions: Vec<u64> = (expected_version + 1..=version).collect();
    let columns = EventColumns::new(events, &versions)?;
    if !columns.is_empty() {
        insert_stream_events(&mut tx, aggregate, id, expected_version, &columns).await?;
    }
    if let Some(idem) = idempotency {
        if let Err(error) = insert_idempotency(&mut tx, aggregate, id, idem, version).await {
            if is_race(&error) {
                return finish_idempotency_race(pool, aggregate, id, idem).await;
            }
            return Err(error);
        }
    }
    deliver_and_commit(tx, aggregate, id, &columns, expected_version).await?;
    Ok(triad_runtime::ApplyOutcome::Applied { version })
}
