//! `triad-store-postgres`: the [`Store`] port on PostgreSQL (sqlx, rustls).
//!
//! Three tables (see `migrations/`): `triad_events` (event-sourced streams), `triad_states`
//! (state-stored rows) and `triad_outbox` (written in the same transaction as every change).
//! Concurrency is optimistic: a writer that loaded an old version gets
//! [`StoreError::Conflict`].
//!
//! ```no_run
//! # async fn demo() -> Result<(), triad_runtime::StoreError> {
//! let store = triad_store_postgres::PostgresStore::connect("postgres://triad@localhost/triad").await?;
//! store.migrate().await?;
//! # Ok(()) }
//! ```

use serde_json::Value;
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};
use sqlx::{Postgres, Row, Transaction};
use triad_runtime::{NewEvent, OutboxMessage, Store, StoreError, StoredEvent};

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
    /// Connects with a small pool (5 connections). `url` is a libpq-style URL; for RDS use
    /// `sslmode=verify-full` (see `docs/infra.md`).
    ///
    /// # Errors
    /// Connection or TLS failures.
    pub async fn connect(url: &str) -> Result<Self, StoreError> {
        let pool = PgPoolOptions::new()
            .max_connections(5)
            .connect(url)
            .await
            .map_err(backend)?;
        Ok(Self { pool })
    }

    /// Like [`connect`](Self::connect), but sets the password separately (e.g. injected from
    /// AWS Secrets Manager as `DATABASE_PASSWORD`), so it never has to be URL-encoded or stored
    /// inside the URL. `None` behaves like `connect`.
    ///
    /// # Errors
    /// Invalid URL, connection or TLS failures.
    pub async fn connect_with_password(
        url: &str,
        password: Option<&str>,
    ) -> Result<Self, StoreError> {
        let mut options: PgConnectOptions = url.parse().map_err(backend)?;
        if let Some(password) = password {
            options = options.password(password);
        }
        let pool = PgPoolOptions::new()
            .max_connections(5)
            .connect_with(options)
            .await
            .map_err(backend)?;
        Ok(Self { pool })
    }

    /// Wraps an existing pool.
    pub fn from_pool(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Applies the embedded migrations (idempotent).
    ///
    /// # Errors
    /// Migration failures.
    pub async fn migrate(&self) -> Result<(), StoreError> {
        MIGRATOR.run(&self.pool).await.map_err(backend)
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

/// Adds one outbox row per event; `versions[i]` is the version recorded for `events[i]`
/// (its stream version when event-sourced, the row's new version when state-stored).
async fn insert_outbox(
    tx: &mut Transaction<'_, Postgres>,
    aggregate: &str,
    id: &str,
    versions: &[u64],
    events: &[NewEvent],
) -> Result<(), StoreError> {
    for (event, &version) in events.iter().zip(versions) {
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
    }
    Ok(())
}

impl Store for PostgresStore {
    async fn load_events(&self, aggregate: &str, id: &str) -> Result<Vec<StoredEvent>, StoreError> {
        let rows = sqlx::query(
            "SELECT version, event_type, payload FROM triad_events \
             WHERE aggregate = $1 AND stream_id = $2 ORDER BY version",
        )
        .bind(aggregate)
        .bind(id)
        .fetch_all(&self.pool)
        .await
        .map_err(backend)?;
        rows.into_iter()
            .map(|row| {
                Ok(StoredEvent {
                    version: to_u64(row.try_get("version").map_err(backend)?)?,
                    event_type: row.try_get("event_type").map_err(backend)?,
                    payload: row.try_get("payload").map_err(backend)?,
                })
            })
            .collect()
    }

    async fn append_events(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        events: &[NewEvent],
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
        let mut version = expected_version;
        for event in events {
            version += 1;
            let inserted = sqlx::query(
                "INSERT INTO triad_events (aggregate, stream_id, version, event_type, payload) \
                 VALUES ($1, $2, $3, $4, $5)",
            )
            .bind(aggregate)
            .bind(id)
            .bind(to_i64(version)?)
            .bind(&event.event_type)
            .bind(&event.payload)
            .execute(&mut *tx)
            .await;
            match inserted {
                Ok(_) => {}
                // A concurrent writer inserted the same version first.
                Err(e) if is_unique_violation(&e) => {
                    return Err(StoreError::Conflict {
                        expected: expected_version,
                    });
                }
                Err(e) => return Err(backend(e)),
            }
        }
        let versions: Vec<u64> = (expected_version + 1..=version).collect();
        insert_outbox(&mut tx, aggregate, id, &versions, events).await?;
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
        insert_outbox(&mut tx, aggregate, id, &vec![version; events.len()], events).await?;
        tx.commit().await.map_err(backend)?;
        Ok(version)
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
