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

use std::time::{Duration, Instant};

use serde_json::Value;
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};
use sqlx::{Postgres, Row, Transaction};
use triad_runtime::{
    EnrichedEvent, EventMeta, EventWrite, LogRecord, NewEvent, OutboxMessage, Store, StoreError,
    StoredEvent, new_event_id,
};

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

/// A [`Store`] backed by a PostgreSQL connection pool.
#[derive(Clone)]
pub struct PostgresStore {
    pool: PgPool,
}

fn backend(error: impl std::fmt::Display) -> StoreError {
    StoreError::Backend(error.to_string())
}

fn is_unique_violation(error: &sqlx::Error) -> bool {
    error
        .as_database_error()
        .and_then(|e| e.code())
        .is_some_and(|code| code == "23505")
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
        Ok(Self { pool })
    }

    /// Wraps an existing pool.
    pub fn from_pool(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Applies the embedded migrations to [`MIGRATION_TABLE`] (idempotent).
    ///
    /// Safe to call on every start, including when the application has its own sqlx migrations
    /// in `_sqlx_migrations`. A checksum mismatch or a triad version this crate does not contain
    /// is an error that names `triad_schema_migrations` rather than sqlx's default table.
    ///
    /// # Errors
    /// Migration failures.
    pub async fn migrate(&self) -> Result<(), StoreError> {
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
        .execute(&self.pool)
        .await
        .map_err(backend)?;

        let rows = sqlx::query(&format!(
            "SELECT version, checksum FROM {MIGRATION_TABLE} WHERE success ORDER BY version"
        ))
        .fetch_all(&self.pool)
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
            let mut tx = self.pool.begin().await.map_err(backend)?;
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

fn meta_of(event: &EventWrite) -> EventMeta {
    event.meta.clone()
}

/// Adds one outbox row and one global-log row per event. `event_ids[i]` belongs to `events[i]`.
async fn insert_delivery(
    tx: &mut Transaction<'_, Postgres>,
    aggregate: &str,
    id: &str,
    versions: &[u64],
    events: &[EventWrite],
    event_ids: &[String],
) -> Result<(), StoreError> {
    for ((event, &version), event_id) in events.iter().zip(versions).zip(event_ids) {
        sqlx::query(
            "INSERT INTO triad_outbox (aggregate, stream_id, version, event_type, payload) \
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(aggregate)
        .bind(id)
        .bind(to_i64(version)?)
        .bind(&event.event_type)
        .bind(&event.payload)
        .execute(&mut **tx)
        .await
        .map_err(backend)?;
        let meta = meta_of(event);
        sqlx::query(
            "INSERT INTO triad_log \
             (event_id, aggregate, stream_id, stream_version, schema_version, event_type, payload, \
              actor, tenant, correlation_id, causation_id) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(event_id)
        .bind(aggregate)
        .bind(id)
        .bind(to_i64(version)?)
        .bind(i32::try_from(event.schema_version).map_err(backend)?)
        .bind(&event.event_type)
        .bind(&event.payload)
        .bind(&meta.actor)
        .bind(&meta.tenant)
        .bind(&meta.correlation_id)
        .bind(&meta.causation_id)
        .execute(&mut **tx)
        .await
        .map_err(backend)?;
    }
    Ok(())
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
        let mut tx = self.pool.begin().await.map_err(backend)?;
        let current: i64 = sqlx::query_scalar(
            "SELECT COALESCE(MAX(version), 0) FROM triad_events WHERE aggregate = $1 AND stream_id = $2",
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
        let event_ids: Vec<String> = events.iter().map(|_| new_event_id()).collect();
        let mut version = expected_version;
        for (event, event_id) in events.iter().zip(&event_ids) {
            version += 1;
            let meta = meta_of(event);
            let inserted = sqlx::query(
                "INSERT INTO triad_events \
                 (aggregate, stream_id, version, event_type, payload, schema_version, event_id, \
                  actor, tenant, correlation_id, causation_id) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
            )
            .bind(aggregate)
            .bind(id)
            .bind(to_i64(version)?)
            .bind(&event.event_type)
            .bind(&event.payload)
            .bind(i32::try_from(event.schema_version).map_err(backend)?)
            .bind(event_id)
            .bind(&meta.actor)
            .bind(&meta.tenant)
            .bind(&meta.correlation_id)
            .bind(&meta.causation_id)
            .execute(&mut *tx)
            .await;
            match inserted {
                Ok(_) => {}
                Err(e) if is_unique_violation(&e) => {
                    return Err(StoreError::Conflict {
                        expected: expected_version,
                    });
                }
                Err(e) => return Err(backend(e)),
            }
        }
        let versions: Vec<u64> = (expected_version + 1..=version).collect();
        insert_delivery(&mut tx, aggregate, id, &versions, events, &event_ids).await?;
        tx.commit().await.map_err(|e| {
            if is_unique_violation(&e) {
                StoreError::Conflict {
                    expected: expected_version,
                }
            } else {
                backend(e)
            }
        })?;
        Ok(version)
    }

    async fn save_state_writes(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        state: &Value,
        events: &[EventWrite],
    ) -> Result<u64, StoreError> {
        let conflict = StoreError::Conflict {
            expected: expected_version,
        };
        let version = expected_version + 1;
        let mut tx = self.pool.begin().await.map_err(backend)?;
        let affected = if expected_version == 0 {
            match sqlx::query(
                "INSERT INTO triad_states (aggregate, stream_id, version, state) VALUES ($1, $2, 1, $3)",
            )
            .bind(aggregate)
            .bind(id)
            .bind(state)
            .execute(&mut *tx)
            .await
            {
                Ok(done) => done.rows_affected(),
                Err(e) if is_unique_violation(&e) => return Err(conflict),
                Err(e) => return Err(backend(e)),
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
            .execute(&mut *tx)
            .await
            .map_err(backend)?
            .rows_affected()
        };
        if affected != 1 {
            return Err(conflict);
        }
        let event_ids: Vec<String> = events.iter().map(|_| new_event_id()).collect();
        insert_delivery(
            &mut tx,
            aggregate,
            id,
            &vec![version; events.len()],
            events,
            &event_ids,
        )
        .await?;
        tx.commit().await.map_err(backend)?;
        Ok(version)
    }

    async fn load_enriched(
        &self,
        aggregate: &str,
        id: &str,
    ) -> Result<Vec<EnrichedEvent>, StoreError> {
        let rows = sqlx::query(
            "SELECT version, event_type, payload, schema_version, event_id, actor, tenant, \
             correlation_id, causation_id FROM triad_events \
             WHERE aggregate = $1 AND stream_id = $2 ORDER BY version",
        )
        .bind(aggregate)
        .bind(id)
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
        let rows = sqlx::query(
            "SELECT position, event_id, aggregate, stream_id, stream_version, schema_version, \
             event_type, payload, actor, tenant, correlation_id, causation_id \
             FROM triad_log WHERE position > $1 ORDER BY position LIMIT $2",
        )
        .bind(to_i64(after_position)?)
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await
        .map_err(backend)?;
        rows.into_iter()
            .map(|row| {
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
                    meta: row_meta(&row)?,
                })
            })
            .collect()
    }

    /// Claims up to `limit` pending rows for a 30-second lease (`FOR UPDATE SKIP LOCKED`), so
    /// concurrent relays never receive the same row at the same time.
    async fn pending_outbox(&self, limit: u32) -> Result<Vec<OutboxMessage>, StoreError> {
        let rows = sqlx::query(
            "UPDATE triad_outbox SET claimed_until = now() + interval '30 seconds' \
             WHERE id IN ( \
               SELECT id FROM triad_outbox \
               WHERE published_at IS NULL AND (claimed_until IS NULL OR claimed_until < now()) \
               ORDER BY id LIMIT $1 FOR UPDATE SKIP LOCKED) \
             RETURNING id, aggregate, stream_id, version, event_type, payload",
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
}
