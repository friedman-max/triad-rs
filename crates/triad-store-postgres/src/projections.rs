//! Projection rows, checkpoints and set-aside events on Postgres.
//!
//! `append` and `read_all` are not touched. The runner reads the log through `read_all` and
//! writes rows here, in their own transaction, with the checkpoint.

use sqlx::{Postgres, Row};
use triad_core::projection::{ColumnChange, ColumnDef, diff_columns, is_safe_ident};
use triad_runtime::{
    AsideEvent, AsideStatus, PrepareOutcome, ProjectionCommit, ProjectionMeta, StoreError,
};

use crate::{PostgresStore, backend, to_i64};

fn ident(name: &str) -> Result<(), StoreError> {
    if name.starts_with("triad_") {
        return Err(StoreError::Backend(format!(
            "refusing projection table or column `{name}`: names starting with triad_ belong to the event store"
        )));
    }
    if is_safe_ident(name) {
        Ok(())
    } else {
        Err(StoreError::Backend(format!(
            "`{name}` is not a safe SQL identifier"
        )))
    }
}

/// Quotes an identifier. The charset has no quotes or spaces, so this only protects reserved words.
fn q(name: &str) -> String {
    format!("\"{name}\"")
}

const OWNED_COMMENT: &str = "triad-projection";

/// Two-int advisory-lock keys. `pg_try_advisory_lock(int, int)` has its own namespace, separate
/// from the single-bigint locks `migrate` and the log use. The pair is an FNV-1a hash of
/// `triad-projection:{name}:{version}`, so two projections do not share a lock and a hash of
/// zero is replaced (Postgres treats `(0, 0)` as a real key, and we keep it off the origin).
fn lock_keys(name: &str, version: u32) -> (i32, i32) {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in format!("triad-projection:{name}:{version}").bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let first = hash as i32;
    let second = (hash >> 32) as i32;
    if first == 0 && second == 0 {
        (7_482_190, 3)
    } else {
        (first, second)
    }
}

impl PostgresStore {
    pub(crate) async fn projection_try_lock(
        &self,
        name: &str,
        version: u32,
        holder: &str,
    ) -> Result<bool, StoreError> {
        let key = (name.to_owned(), version);
        let existing = {
            let mut guard = self
                .projection_locks
                .lock()
                .map_err(|err| backend(err.to_string()))?;
            guard.remove(&key)
        };
        if let Some((current, mut connection)) = existing {
            if current != holder {
                self.projection_locks
                    .lock()
                    .map_err(|err| backend(err.to_string()))?
                    .insert(key, (current, connection));
                return Ok(false);
            }
            // The map can outlive the session. A dead connection means the advisory lock is gone.
            let alive = sqlx::query("SELECT 1")
                .execute(&mut *connection)
                .await
                .is_ok();
            if alive {
                self.projection_locks
                    .lock()
                    .map_err(|err| backend(err.to_string()))?
                    .insert(key, (holder.to_owned(), connection));
                return Ok(true);
            }
        }
        let (first, second) = lock_keys(name, version);
        let mut connection = self.pool().acquire().await.map_err(backend)?;
        let locked: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1, $2)")
            .bind(first)
            .bind(second)
            .fetch_one(&mut *connection)
            .await
            .map_err(backend)?;
        if !locked {
            return Ok(false);
        }
        self.projection_locks
            .lock()
            .map_err(|err| backend(err.to_string()))?
            .insert(key, (holder.to_owned(), connection));
        Ok(true)
    }

    pub(crate) async fn projection_unlock(
        &self,
        name: &str,
        version: u32,
        _holder: &str,
    ) -> Result<(), StoreError> {
        let key = (name.to_owned(), version);
        let Some((_, mut connection)) = ({
            let mut guard = self
                .projection_locks
                .lock()
                .map_err(|err| backend(err.to_string()))?;
            match guard.get(&key) {
                Some((current, _)) if current == _holder => guard.remove(&key),
                _ => None,
            }
        }) else {
            return Ok(());
        };
        let (first, second) = lock_keys(name, version);
        if let Err(error) = sqlx::query("SELECT pg_advisory_unlock($1, $2)")
            .bind(first)
            .bind(second)
            .execute(&mut *connection)
            .await
        {
            // Do not return a connection that might still hold the session lock to the pool.
            drop(connection);
            return Err(backend(error));
        }
        Ok(())
    }

    pub(crate) async fn projection_metas(
        &self,
        name: &str,
    ) -> Result<Vec<ProjectionMeta>, StoreError> {
        let rows = sqlx::query(
            "SELECT name, version, active, schema_hash, storage, holder, position \
             FROM triad_projection_meta WHERE name = $1 ORDER BY version",
        )
        .bind(name)
        .fetch_all(self.pool())
        .await
        .map_err(backend)?;
        rows.iter().map(meta_from_row).collect()
    }

    pub(crate) async fn projection_statuses(&self) -> Result<Vec<ProjectionMeta>, StoreError> {
        let rows = sqlx::query(
            "SELECT name, version, active, schema_hash, storage, holder, position \
             FROM triad_projection_meta ORDER BY name, version",
        )
        .fetch_all(self.pool())
        .await
        .map_err(backend)?;
        rows.iter().map(meta_from_row).collect()
    }

    pub(crate) async fn projection_upsert_meta(
        &self,
        meta: &ProjectionMeta,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO triad_projection_meta \
             (name, version, active, schema_hash, storage, holder, position) \
             VALUES ($1, $2, $3, $4, $5, $6, $7) \
             ON CONFLICT (name, version) DO NOTHING",
        )
        .bind(&meta.name)
        .bind(i32::try_from(meta.version).map_err(backend)?)
        .bind(meta.active)
        .bind(&meta.schema_hash)
        .bind(&meta.storage)
        .bind(&meta.holder)
        .bind(to_i64(meta.position)?)
        .execute(self.pool())
        .await
        .map(|_| ())
        .map_err(backend)
    }

    pub(crate) async fn projection_commit(
        &self,
        commit: &ProjectionCommit,
    ) -> Result<bool, StoreError> {
        let mut tx = self.pool().begin().await.map_err(backend)?;
        let wrote = write_commit(&mut tx, commit).await?;
        if !wrote {
            tx.rollback().await.map_err(backend)?;
            return Ok(false);
        }
        // Same channel as a log append, so a live query wakes after the rows are visible.
        // Every log follower wakes too. A separate channel is the follow-up if that shows
        // up in profiles. Delivered on commit. A missed NOTIFY is caught by the next wake.
        sqlx::query("SELECT pg_notify('triad_log', '')")
            .execute(&mut *tx)
            .await
            .map_err(backend)?;
        tx.commit().await.map_err(backend)?;
        Ok(true)
    }

    pub(crate) async fn projection_row(
        &self,
        name: &str,
        version: u32,
        key: &str,
        table: Option<&str>,
    ) -> Result<Option<serde_json::Value>, StoreError> {
        if let Some(table) = table {
            let columns = live_columns(self.pool(), table).await?;
            let rows = read_table(self.pool(), table, &columns, Some(key)).await?;
            return Ok(rows.into_iter().next().map(|(_, doc)| doc));
        }
        let doc: Option<serde_json::Value> = sqlx::query_scalar(
            "SELECT doc FROM triad_projection_rows \
             WHERE projection = $1 AND version = $2 AND row_key = $3",
        )
        .bind(name)
        .bind(i32::try_from(version).map_err(backend)?)
        .bind(key)
        .fetch_optional(self.pool())
        .await
        .map_err(backend)?;
        Ok(doc)
    }

    pub(crate) async fn projection_rows(
        &self,
        name: &str,
        version: u32,
        table: Option<&str>,
    ) -> Result<Vec<(String, serde_json::Value)>, StoreError> {
        if let Some(table) = table {
            let columns = live_columns(self.pool(), table).await?;
            return read_table(self.pool(), table, &columns, None).await;
        }
        let rows = sqlx::query(
            "SELECT row_key, doc FROM triad_projection_rows \
             WHERE projection = $1 AND version = $2 ORDER BY row_key",
        )
        .bind(name)
        .bind(i32::try_from(version).map_err(backend)?)
        .fetch_all(self.pool())
        .await
        .map_err(backend)?;
        rows.iter()
            .map(|row| {
                Ok((
                    row.try_get("row_key").map_err(backend)?,
                    row.try_get("doc").map_err(backend)?,
                ))
            })
            .collect()
    }

    pub(crate) async fn projection_rows_page(
        &self,
        query: &triad_runtime::ProjectionRowsQuery,
    ) -> Result<Vec<(String, serde_json::Value)>, StoreError> {
        let limit = i64::from(triad_runtime::page_limit(query.limit));
        let after = if query.after_key.is_empty() {
            None
        } else {
            Some(query.after_key.as_str())
        };
        let search = if query.search.is_empty() {
            None
        } else {
            Some(triad_runtime::like_contains(&query.search))
        };
        if let Some(table) = query.table.as_deref() {
            return read_table_page(self.pool(), table, after, search.as_deref(), limit).await;
        }
        let rows = sqlx::query(
            "SELECT row_key, doc FROM triad_projection_rows \
             WHERE projection = $1 AND version = $2 \
               AND ($3::text IS NULL OR row_key > $3) \
               AND ($4::text IS NULL OR row_key ILIKE $4 ESCAPE '\\' OR doc::text ILIKE $4 ESCAPE '\\') \
             ORDER BY row_key LIMIT $5",
        )
        .bind(&query.name)
        .bind(i32::try_from(query.version).map_err(backend)?)
        .bind(after)
        .bind(search)
        .bind(limit)
        .fetch_all(self.pool())
        .await
        .map_err(backend)?;
        rows.iter()
            .map(|row| {
                Ok((
                    row.try_get("row_key").map_err(backend)?,
                    row.try_get("doc").map_err(backend)?,
                ))
            })
            .collect()
    }

    pub(crate) async fn projection_aside(
        &self,
        name: &str,
        version: u32,
    ) -> Result<Vec<AsideEvent>, StoreError> {
        let rows = sqlx::query(
            "SELECT position, aggregate, stream_id, event_id, event_type, schema_version, \
             stream_version, payload, actor, tenant, correlation_id, causation_id, message, status \
             FROM triad_projection_aside WHERE projection = $1 AND version = $2 \
             ORDER BY position",
        )
        .bind(name)
        .bind(i32::try_from(version).map_err(backend)?)
        .fetch_all(self.pool())
        .await
        .map_err(backend)?;
        rows.iter().map(aside_from_row).collect()
    }

    pub(crate) async fn projection_prepare_table(
        &self,
        table: &str,
        columns: &[ColumnDef],
        mode: triad_runtime::TableMigrate,
    ) -> Result<PrepareOutcome, StoreError> {
        ident(table)?;
        for column in columns {
            ident(&column.name)?;
        }
        if !table_exists(self.pool(), table).await? {
            create_table(self.pool(), table, columns).await?;
            mark_owned(self.pool(), table).await?;
            return Ok(PrepareOutcome::Created);
        }
        if !table_owned(self.pool(), table).await? {
            return Ok(PrepareOutcome::Blocked {
                sql: vec![format!(
                    "-- refusing to alter {table}: triad did not create this table"
                )],
            });
        }
        let have = live_columns(self.pool(), table).await?;
        let changes = diff_columns(&have, columns);
        if changes.is_empty() {
            return Ok(PrepareOutcome::Unchanged);
        }
        let sql = triad_runtime::migration_sql(table, &have, columns);
        let drops = changes
            .iter()
            .any(|change| matches!(change, ColumnChange::Drop { .. }));
        let allowed = match mode {
            triad_runtime::TableMigrate::Off => false,
            triad_runtime::TableMigrate::Extend => !drops,
            triad_runtime::TableMigrate::Destructive => true,
        };
        if !allowed {
            return Ok(PrepareOutcome::Blocked { sql });
        }
        apply_changes(self.pool(), table, &changes, mode).await?;
        Ok(PrepareOutcome::Migrated { sql })
    }

    pub(crate) async fn projection_reset(
        &self,
        name: &str,
        version: u32,
        table: Option<&str>,
        schema_hash: &str,
    ) -> Result<(), StoreError> {
        let mut tx = self.pool().begin().await.map_err(backend)?;
        let version_i = i32::try_from(version).map_err(backend)?;
        if let Some(table) = table {
            ident(table)?;
            sqlx::query(&format!("DELETE FROM {}", q(table)))
                .execute(&mut *tx)
                .await
                .map_err(backend)?;
        } else {
            sqlx::query("DELETE FROM triad_projection_rows WHERE projection = $1 AND version = $2")
                .bind(name)
                .bind(version_i)
                .execute(&mut *tx)
                .await
                .map_err(backend)?;
        }
        sqlx::query("DELETE FROM triad_projection_aside WHERE projection = $1 AND version = $2")
            .bind(name)
            .bind(version_i)
            .execute(&mut *tx)
            .await
            .map_err(backend)?;
        sqlx::query(
            "UPDATE triad_projection_meta SET position = 0, schema_hash = $3, updated_at = now() \
             WHERE name = $1 AND version = $2",
        )
        .bind(name)
        .bind(version_i)
        .bind(schema_hash)
        .execute(&mut *tx)
        .await
        .map_err(backend)?;
        tx.commit().await.map_err(backend)?;
        Ok(())
    }
}

/// Writes `commit` and rolls the transaction back. Tests use this to prove a crash between the
/// row write and the checkpoint leaves nothing behind.
///
/// # Errors
/// Store failures from the writes themselves.
#[doc(hidden)]
pub async fn projection_commit_rolls_back(
    store: &PostgresStore,
    commit: &ProjectionCommit,
) -> Result<(), StoreError> {
    let mut tx = store.pool().begin().await.map_err(backend)?;
    let _ = write_commit(&mut tx, commit).await?;
    Ok(())
}

async fn write_commit(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    commit: &ProjectionCommit,
) -> Result<bool, StoreError> {
    let version = i32::try_from(commit.version).map_err(backend)?;
    let position = to_i64(commit.new_position)?;
    for (key, value) in &commit.rows {
        match (&commit.table, value) {
            (None, Some(doc)) => {
                sqlx::query(
                    "INSERT INTO triad_projection_rows (projection, version, row_key, doc, position) \
                     VALUES ($1, $2, $3, $4, $5) \
                     ON CONFLICT (projection, version, row_key) DO UPDATE \
                     SET doc = EXCLUDED.doc, position = EXCLUDED.position",
                )
                .bind(&commit.name)
                .bind(version)
                .bind(key)
                .bind(doc)
                .bind(position)
                .execute(&mut **tx)
                .await
                .map_err(backend)?;
            }
            (None, None) => {
                sqlx::query(
                    "DELETE FROM triad_projection_rows \
                     WHERE projection = $1 AND version = $2 AND row_key = $3",
                )
                .bind(&commit.name)
                .bind(version)
                .bind(key)
                .execute(&mut **tx)
                .await
                .map_err(backend)?;
            }
            (Some(table), Some(doc)) => {
                ident(table)?;
                upsert_table(tx, table, &commit.columns, key, position, doc).await?;
            }
            (Some(table), None) => {
                ident(table)?;
                sqlx::query(&format!("DELETE FROM {} WHERE triad_key = $1", q(table)))
                    .bind(key)
                    .execute(&mut **tx)
                    .await
                    .map_err(backend)?;
            }
        }
    }
    for position in &commit.clear_aside {
        sqlx::query(
            "DELETE FROM triad_projection_aside \
             WHERE projection = $1 AND version = $2 AND position = $3",
        )
        .bind(&commit.name)
        .bind(version)
        .bind(to_i64(*position)?)
        .execute(&mut **tx)
        .await
        .map_err(backend)?;
    }
    for event in &commit.aside {
        sqlx::query(
            "INSERT INTO triad_projection_aside \
             (projection, version, position, aggregate, stream_id, event_id, event_type, \
              schema_version, stream_version, payload, actor, tenant, correlation_id, \
              causation_id, message, status) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16) \
             ON CONFLICT (projection, version, position) DO UPDATE SET \
               message = EXCLUDED.message, status = EXCLUDED.status",
        )
        .bind(&commit.name)
        .bind(version)
        .bind(to_i64(event.position)?)
        .bind(&event.aggregate)
        .bind(&event.stream_id)
        .bind(&event.event_id)
        .bind(&event.event_type)
        .bind(i32::try_from(event.schema_version).map_err(backend)?)
        .bind(to_i64(event.stream_version)?)
        .bind(&event.payload)
        .bind(&event.actor)
        .bind(&event.tenant)
        .bind(&event.correlation_id)
        .bind(&event.causation_id)
        .bind(&event.message)
        .bind(event.status.as_str())
        .execute(&mut **tx)
        .await
        .map_err(backend)?;
    }
    let updated = sqlx::query(
        "INSERT INTO triad_projection_meta \
         (name, version, active, schema_hash, storage, holder, position) \
         VALUES ($1, $2, $3, $4, $5, $6, $7) \
         ON CONFLICT (name, version) DO UPDATE SET \
           position = EXCLUDED.position, schema_hash = EXCLUDED.schema_hash, \
           storage = EXCLUDED.storage, holder = EXCLUDED.holder, \
           active = CASE WHEN $8 THEN true ELSE triad_projection_meta.active END, \
           updated_at = now() \
         WHERE triad_projection_meta.position = $9",
    )
    .bind(&commit.name)
    .bind(version)
    .bind(commit.make_active)
    .bind(&commit.schema_hash)
    .bind(&commit.storage)
    .bind(&commit.holder)
    .bind(position)
    .bind(commit.make_active)
    .bind(to_i64(commit.expected_position)?)
    .execute(&mut **tx)
    .await
    .map_err(backend)?;
    if updated.rows_affected() == 0 {
        return Ok(false);
    }
    if commit.make_active {
        sqlx::query(
            "UPDATE triad_projection_meta SET active = (version = $2), updated_at = now() \
             WHERE name = $1",
        )
        .bind(&commit.name)
        .bind(version)
        .execute(&mut **tx)
        .await
        .map_err(backend)?;
    }
    Ok(true)
}

fn meta_from_row(row: &sqlx::postgres::PgRow) -> Result<ProjectionMeta, StoreError> {
    let version: i32 = row.try_get("version").map_err(backend)?;
    let position: i64 = row.try_get("position").map_err(backend)?;
    Ok(ProjectionMeta {
        name: row.try_get("name").map_err(backend)?,
        version: u32::try_from(version).map_err(backend)?,
        active: row.try_get("active").map_err(backend)?,
        schema_hash: row.try_get("schema_hash").map_err(backend)?,
        storage: row.try_get("storage").map_err(backend)?,
        holder: row.try_get("holder").map_err(backend)?,
        position: u64::try_from(position).map_err(backend)?,
    })
}

fn aside_from_row(row: &sqlx::postgres::PgRow) -> Result<AsideEvent, StoreError> {
    let position: i64 = row.try_get("position").map_err(backend)?;
    let schema_version: i32 = row.try_get("schema_version").map_err(backend)?;
    let stream_version: i64 = row.try_get("stream_version").map_err(backend)?;
    let status: String = row.try_get("status").map_err(backend)?;
    Ok(AsideEvent {
        position: u64::try_from(position).map_err(backend)?,
        aggregate: row.try_get("aggregate").map_err(backend)?,
        stream_id: row.try_get("stream_id").map_err(backend)?,
        event_id: row.try_get("event_id").map_err(backend)?,
        event_type: row.try_get("event_type").map_err(backend)?,
        schema_version: u32::try_from(schema_version).map_err(backend)?,
        stream_version: u64::try_from(stream_version).map_err(backend)?,
        payload: row.try_get("payload").map_err(backend)?,
        actor: row.try_get("actor").map_err(backend)?,
        tenant: row.try_get("tenant").map_err(backend)?,
        correlation_id: row.try_get("correlation_id").map_err(backend)?,
        causation_id: row.try_get("causation_id").map_err(backend)?,
        message: row.try_get("message").map_err(backend)?,
        status: AsideStatus::parse(&status),
    })
}

async fn table_exists(pool: &sqlx::PgPool, table: &str) -> Result<bool, StoreError> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM information_schema.tables \
         WHERE table_schema = current_schema() AND table_name = $1)",
    )
    .bind(table)
    .fetch_one(pool)
    .await
    .map_err(backend)?;
    Ok(exists)
}

async fn live_columns(pool: &sqlx::PgPool, table: &str) -> Result<Vec<ColumnDef>, StoreError> {
    let rows = sqlx::query(
        "SELECT column_name, udt_name FROM information_schema.columns \
         WHERE table_schema = current_schema() AND table_name = $1 ORDER BY ordinal_position",
    )
    .bind(table)
    .fetch_all(pool)
    .await
    .map_err(backend)?;
    let mut columns = Vec::new();
    for row in rows {
        let name: String = row.try_get("column_name").map_err(backend)?;
        if name == "triad_key" || name == "triad_position" {
            continue;
        }
        let udt: String = row.try_get("udt_name").map_err(backend)?;
        columns.push(ColumnDef {
            name,
            sql_type: match udt.as_str() {
                "int8" => "bigint",
                "float8" => "double precision",
                "bool" => "boolean",
                "jsonb" => "jsonb",
                other => other,
            }
            .to_owned(),
            nullable: true,
        });
    }
    Ok(columns)
}

async fn mark_owned(pool: &sqlx::PgPool, table: &str) -> Result<(), StoreError> {
    sqlx::query(&format!(
        "COMMENT ON TABLE {} IS '{OWNED_COMMENT}'",
        q(table)
    ))
    .execute(pool)
    .await
    .map(|_| ())
    .map_err(backend)
}

async fn table_owned(pool: &sqlx::PgPool, table: &str) -> Result<bool, StoreError> {
    let comment: Option<String> = sqlx::query_scalar(
        "SELECT obj_description(c.oid, 'pg_class') FROM pg_class c \
         JOIN pg_namespace n ON n.oid = c.relnamespace \
         WHERE n.nspname = current_schema() AND c.relname = $1",
    )
    .bind(table)
    .fetch_one(pool)
    .await
    .map_err(backend)?;
    Ok(comment.as_deref() == Some(OWNED_COMMENT))
}

async fn create_table(
    pool: &sqlx::PgPool,
    table: &str,
    columns: &[ColumnDef],
) -> Result<(), StoreError> {
    let mut body = "triad_key TEXT PRIMARY KEY, triad_position BIGINT NOT NULL".to_owned();
    for column in columns {
        body.push_str(&format!(", {} {}", q(&column.name), column.sql_type));
    }
    sqlx::query(&format!("CREATE TABLE {} ({body})", q(table)))
        .execute(pool)
        .await
        .map(|_| ())
        .map_err(backend)
}

fn is_cast_error(error: &sqlx::Error) -> bool {
    let Some(code) = error.as_database_error().and_then(|db| db.code()) else {
        return false;
    };
    let code = code.as_ref();
    code.starts_with("22") || code == "42846"
}

async fn apply_changes(
    pool: &sqlx::PgPool,
    table: &str,
    changes: &[ColumnChange],
    mode: triad_runtime::TableMigrate,
) -> Result<(), StoreError> {
    let table_sql = q(table);
    let mut tx = pool.begin().await.map_err(backend)?;
    for change in changes {
        match change {
            ColumnChange::Add(column) => {
                sqlx::query(&format!(
                    "ALTER TABLE {table_sql} ADD COLUMN {} {}",
                    q(&column.name),
                    column.sql_type
                ))
                .execute(&mut *tx)
                .await
                .map_err(backend)?;
            }
            ColumnChange::Drop { name } => {
                if mode != triad_runtime::TableMigrate::Destructive {
                    return Err(StoreError::Backend(format!(
                        "refusing to drop column {name}; column drops are opt-in"
                    )));
                }
                sqlx::query(&format!("ALTER TABLE {table_sql} DROP COLUMN {}", q(name)))
                    .execute(&mut *tx)
                    .await
                    .map_err(backend)?;
            }
            ColumnChange::Retype { name, to, .. } => {
                sqlx::query("SAVEPOINT triad_retype")
                    .execute(&mut *tx)
                    .await
                    .map_err(backend)?;
                let cast = format!(
                    "ALTER TABLE {table_sql} ALTER COLUMN {} TYPE {to} USING {}::{to}",
                    q(name),
                    q(name)
                );
                match sqlx::query(&cast).execute(&mut *tx).await {
                    Ok(_) => {
                        sqlx::query("RELEASE SAVEPOINT triad_retype")
                            .execute(&mut *tx)
                            .await
                            .map_err(backend)?;
                    }
                    Err(error) if is_cast_error(&error) => {
                        if mode != triad_runtime::TableMigrate::Destructive {
                            sqlx::query("ROLLBACK TO SAVEPOINT triad_retype")
                                .execute(&mut *tx)
                                .await
                                .map_err(backend)?;
                            return Err(StoreError::Backend(format!(
                                "Postgres cannot convert column {name} to {to}, and dropping it is opt-in"
                            )));
                        }
                        sqlx::query("ROLLBACK TO SAVEPOINT triad_retype")
                            .execute(&mut *tx)
                            .await
                            .map_err(backend)?;
                        sqlx::query(&format!("ALTER TABLE {table_sql} DROP COLUMN {}", q(name)))
                            .execute(&mut *tx)
                            .await
                            .map_err(backend)?;
                        sqlx::query(&format!(
                            "ALTER TABLE {table_sql} ADD COLUMN {} {to}",
                            q(name)
                        ))
                        .execute(&mut *tx)
                        .await
                        .map_err(backend)?;
                        sqlx::query("RELEASE SAVEPOINT triad_retype")
                            .execute(&mut *tx)
                            .await
                            .map_err(backend)?;
                    }
                    Err(error) => return Err(backend(error)),
                }
            }
        }
    }
    tx.commit().await.map_err(backend)?;
    Ok(())
}

async fn upsert_table(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    table: &str,
    columns: &[ColumnDef],
    key: &str,
    position: i64,
    doc: &serde_json::Value,
) -> Result<(), StoreError> {
    let mut names = "triad_key, triad_position".to_owned();
    let mut values = "$1, $2".to_owned();
    let mut updates = "triad_position = EXCLUDED.triad_position".to_owned();
    for (index, column) in columns.iter().enumerate() {
        let n = index + 3;
        let quoted = q(&column.name);
        names.push_str(&format!(", {quoted}"));
        values.push_str(&format!(", ${n}::{}", column.sql_type));
        updates.push_str(&format!(", {quoted} = EXCLUDED.{quoted}"));
    }
    let sql = format!(
        "INSERT INTO {} ({names}) VALUES ({values}) \
         ON CONFLICT (triad_key) DO UPDATE SET {updates}",
        q(table)
    );
    let mut query = sqlx::query(&sql).bind(key).bind(position);
    for column in columns {
        query = query.bind(column_text(doc.get(&column.name)));
    }
    query.execute(&mut **tx).await.map(|_| ()).map_err(backend)
}

fn column_text(value: Option<&serde_json::Value>) -> Option<String> {
    match value {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(text)) => Some(text.clone()),
        Some(serde_json::Value::Bool(flag)) => Some(flag.to_string()),
        Some(other) => Some(other.to_string()),
    }
}

async fn read_table_page(
    pool: &sqlx::PgPool,
    table: &str,
    after: Option<&str>,
    search: Option<&str>,
    limit: i64,
) -> Result<Vec<(String, serde_json::Value)>, StoreError> {
    ident(table)?;
    let columns = live_columns(pool, table).await?;
    let mut select = "triad_key".to_owned();
    let mut search_sql = String::from("triad_key ILIKE $2 ESCAPE '\\'");
    for column in &columns {
        ident(&column.name)?;
        let quoted = q(&column.name);
        select.push_str(&format!(", {quoted}::text AS {quoted}"));
        search_sql.push_str(&format!(" OR {quoted}::text ILIKE $2 ESCAPE '\\'"));
    }
    let sql = format!(
        "SELECT {select} FROM {} \
         WHERE ($1::text IS NULL OR triad_key > $1) \
           AND ($2::text IS NULL OR {search_sql}) \
         ORDER BY triad_key LIMIT $3",
        q(table)
    );
    let rows = sqlx::query(&sql)
        .bind(after)
        .bind(search)
        .bind(limit)
        .fetch_all(pool)
        .await
        .map_err(backend)?;
    rows.iter()
        .map(|row| {
            let key: String = row.try_get("triad_key").map_err(backend)?;
            let mut doc = serde_json::Map::new();
            for column in &columns {
                let text: Option<String> = row.try_get(column.name.as_str()).map_err(backend)?;
                if let Some(text) = text {
                    doc.insert(column.name.clone(), text_to_json(&column.sql_type, &text));
                }
            }
            Ok((key, serde_json::Value::Object(doc)))
        })
        .collect()
}

async fn read_table(
    pool: &sqlx::PgPool,
    table: &str,
    columns: &[ColumnDef],
    only: Option<&str>,
) -> Result<Vec<(String, serde_json::Value)>, StoreError> {
    ident(table)?;
    let mut select = "triad_key".to_owned();
    for column in columns {
        ident(&column.name)?;
        let quoted = q(&column.name);
        select.push_str(&format!(", {quoted}::text AS {quoted}"));
    }
    let table_sql = q(table);
    let sql = if only.is_some() {
        format!("SELECT {select} FROM {table_sql} WHERE triad_key = $1")
    } else {
        format!("SELECT {select} FROM {table_sql} ORDER BY triad_key")
    };
    let mut query = sqlx::query(&sql);
    if let Some(key) = only {
        query = query.bind(key);
    }
    let rows = query.fetch_all(pool).await.map_err(backend)?;
    rows.iter()
        .map(|row| {
            let key: String = row.try_get("triad_key").map_err(backend)?;
            let mut doc = serde_json::Map::new();
            for column in columns {
                let text: Option<String> = row.try_get(column.name.as_str()).map_err(backend)?;
                if let Some(text) = text {
                    doc.insert(column.name.clone(), text_to_json(&column.sql_type, &text));
                }
            }
            Ok((key, serde_json::Value::Object(doc)))
        })
        .collect()
}

fn text_to_json(sql_type: &str, text: &str) -> serde_json::Value {
    match sql_type {
        "bigint" | "double precision" => text
            .parse::<serde_json::Number>()
            .map(serde_json::Value::Number)
            .unwrap_or_else(|_| serde_json::Value::String(text.to_owned())),
        "boolean" => serde_json::Value::Bool(text == "true" || text == "t"),
        "jsonb" => serde_json::from_str(text)
            .unwrap_or_else(|_| serde_json::Value::String(text.to_owned())),
        _ => serde_json::Value::String(text.to_owned()),
    }
}
