//! The projection runner.
//!
//! Background projections take one lock each. Rows and the checkpoint commit together.
//! The log is read only through [`Store::read_all`](crate::Store::read_all).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::Future;
use std::time::Duration;

use tracing::Instrument;

use serde_json::{Map, Value};
use triad_core::projection::{
    change_sql, diff_columns, looks_like_rename, schema_columns, versioned_table,
};
use triad_core::{
    ColumnDef, Declaration, ErasedProjection, Lifecycle, QueryDecl, QueryError, RecordedEvent,
};

use crate::store::{LogRecord, Store, StoreError};

/// How far one projection got on this pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepReport {
    /// Projection name.
    pub name: String,
    /// Version that was written.
    pub version: u32,
    /// Checkpoint after the pass.
    pub position: u64,
    /// Log records read.
    pub applied: u32,
    /// `false` when another runner holds the lock.
    pub leader: bool,
    /// `true` when reads use this version.
    pub active: bool,
    /// `head - position`.
    pub lag: u64,
}

/// Progress of one projection version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectionMeta {
    /// Projection name.
    pub name: String,
    /// Projection version.
    pub version: u32,
    /// Reads use the active version.
    pub active: bool,
    /// Hash of the row schema this version was built with.
    pub schema_hash: String,
    /// `document` or `table:<name>`.
    pub storage: String,
    /// Runner that last committed.
    pub holder: Option<String>,
    /// Last folded log position.
    pub position: u64,
}

/// Why an event is waiting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AsideStatus {
    /// `apply` failed. Later events of this stream wait behind it.
    Failed,
    /// Arrived while the stream was paused.
    Queued,
    /// Dropped by hand.
    Dropped,
}

impl AsideStatus {
    /// `failed`, `queued`, or `dropped`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Failed => "failed",
            Self::Queued => "queued",
            Self::Dropped => "dropped",
        }
    }

    /// Parses [`as_str`](Self::as_str). Anything else is [`Failed`](Self::Failed).
    pub fn parse(text: &str) -> Self {
        match text {
            "queued" => Self::Queued,
            "dropped" => Self::Dropped,
            _ => Self::Failed,
        }
    }
}

/// One event the runner did not fold.
#[derive(Clone, Debug, PartialEq)]
pub struct AsideEvent {
    /// Log position.
    pub position: u64,
    /// Aggregate name.
    pub aggregate: String,
    /// Stream id.
    pub stream_id: String,
    /// Event id.
    pub event_id: String,
    /// Variant name.
    pub event_type: String,
    /// Schema version as stored.
    pub schema_version: u32,
    /// Stream version.
    pub stream_version: u64,
    /// Payload as stored.
    pub payload: Value,
    /// Actor, when stored.
    pub actor: Option<String>,
    /// Tenant, when stored.
    pub tenant: Option<String>,
    /// Correlation id, when stored.
    pub correlation_id: Option<String>,
    /// Causation id, when stored.
    pub causation_id: Option<String>,
    /// What failed.
    pub message: String,
    /// Failed, queued, or dropped.
    pub status: AsideStatus,
}

/// One transaction: rows, set-aside changes, and the checkpoint.
#[derive(Clone, Debug)]
pub struct ProjectionCommit {
    /// Projection name.
    pub name: String,
    /// Version being written.
    pub version: u32,
    /// Checkpoint the runner read.
    pub expected_position: u64,
    /// Checkpoint after this batch.
    pub new_position: u64,
    /// Runner id.
    pub holder: String,
    /// `document` or `table:<name>`.
    pub storage: String,
    /// Row schema hash.
    pub schema_hash: String,
    /// Make this version the one reads use.
    pub make_active: bool,
    /// Rows to write. `None` deletes the key.
    pub rows: Vec<(String, Option<Value>)>,
    /// Dedicated table, or `None` for the shared JSON table.
    pub table: Option<String>,
    /// Columns of `table`.
    pub columns: Vec<ColumnDef>,
    /// New set-aside events.
    pub aside: Vec<AsideEvent>,
    /// Positions to remove from the set-aside list.
    pub clear_aside: Vec<u64>,
}

/// How far `projection_prepare_table` may change a table the runner created.
///
/// Creating a missing table is always allowed. A table triad did not create is never altered.
/// Names starting with `triad_` are refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableMigrate {
    /// Leave an existing table as it is.
    Off,
    /// Add columns and apply casts Postgres accepts. Do not drop columns.
    Extend,
    /// Also drop columns, and recreate a column when Postgres cannot cast it.
    Destructive,
}

/// What preparing a SQL table did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrepareOutcome {
    /// The table already matched.
    Unchanged,
    /// The table did not exist and was created.
    Created,
    /// Columns changed. The runner replays.
    Migrated {
        /// Statements that ran.
        sql: Vec<String>,
    },
    /// Columns differ and automatic changes are off.
    Blocked {
        /// Statements that would have run.
        sql: Vec<String>,
    },
}

/// Why a projection pass failed.
#[derive(Debug, thiserror::Error)]
pub enum ProjectionError {
    /// The store failed.
    #[error("{0}")]
    Store(#[from] StoreError),
    /// Way 1 is off and the table does not match the row type.
    #[error("projection `{projection}` will not start (way 1 is off):\n{sql}")]
    MigrationBlocked {
        /// Projection name.
        projection: String,
        /// SQL that would change the table.
        sql: String,
    },
    /// No projection or query has this name.
    #[error("unknown projection or query `{0}`")]
    Unknown(String),
    /// The code is older than the stored version, or a set-aside position is missing.
    #[error("{0}")]
    Message(String),
}

/// Why a query did not return a document.
#[derive(Debug, thiserror::Error)]
pub enum QueryExecError {
    /// No query has this name.
    #[error("unknown query `{0}`")]
    Unknown(String),
    /// The query returned not found.
    #[error("not found")]
    NotFound,
    /// The query rejected the call, or a fold failed.
    #[error("{0}")]
    Message(String),
    /// Reads still use an older row shape. The new code does not decode it.
    #[error("projection `{projection}` is rebuilding; reads still use version {active_version}")]
    Rebuilding {
        /// Projection name.
        projection: String,
        /// Version currently serving reads.
        active_version: u32,
    },
    /// The store failed, or way 1 refused to start.
    #[error("{0}")]
    Projection(#[from] ProjectionError),
}

/// Releases a projection lock when dropped, including when the driving future is cancelled.
struct Hold<S: Store + Clone + Send + Sync + 'static> {
    store: S,
    name: String,
    version: u32,
    holder: String,
    released: bool,
}

impl<S: Store + Clone + Send + Sync + 'static> Hold<S> {
    async fn release(mut self) {
        if self.released {
            return;
        }
        let _ = self
            .store
            .projection_unlock(&self.name, self.version, &self.holder)
            .await;
        self.released = true;
    }
}

impl<S: Store + Clone + Send + Sync + 'static> Drop for Hold<S> {
    fn drop(&mut self) {
        if self.released {
            return;
        }
        self.released = true;
        let store = self.store.clone();
        let name = self.name.clone();
        let version = self.version;
        let holder = self.holder.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let _ = store.projection_unlock(&name, version, &holder).await;
            });
        }
    }
}

/// One projection version, as the dev dashboard shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectionView {
    /// Name.
    pub name: String,
    /// Version.
    pub version: u32,
    /// Reads use this version.
    pub active: bool,
    /// Checkpoint.
    pub position: u64,
    /// Log head.
    pub head: u64,
    /// `head - position`.
    pub lag: u64,
    /// Runner that last committed.
    pub holder: Option<String>,
    /// Failed and queued events.
    pub set_aside: usize,
    /// `document` or `table:<name>`.
    pub storage: String,
}

#[derive(Clone)]
struct Plan {
    version: u32,
    building: bool,
    table: Option<String>,
    columns: Vec<ColumnDef>,
}

/// Runs the projections registered on an [`triad_core::App`].
pub struct ProjectionRunner<S> {
    store: S,
    projections: Vec<ErasedProjection>,
    queries: Vec<QueryDecl>,
    declarations: HashMap<String, Declaration>,
    auto_migrate: bool,
    allow_drop: bool,
    holder: String,
    batch: u32,
    poll: Duration,
    prepared: std::sync::Mutex<HashMap<String, Plan>>,
}

impl<S: Store + Clone + Send + Sync + 'static> ProjectionRunner<S> {
    /// A runner for `app`. In-place table changes are off until [`auto_migrate`](Self::auto_migrate).
    pub fn new(app: &triad_core::App, store: S) -> Self {
        Self {
            store,
            projections: app.projections().to_vec(),
            queries: app.queries(),
            declarations: app
                .declarations()
                .into_iter()
                .map(|(name, declaration)| (name.to_owned(), declaration))
                .collect(),
            auto_migrate: false,
            allow_drop: false,
            holder: default_holder(),
            batch: 200,
            poll: Duration::from_secs(2),
            prepared: std::sync::Mutex::new(HashMap::new()),
        }
    }

    /// Turns in-place table changes on or off. The default is off: a changed row type does not
    /// start until you bump `VERSION` or call this with `true`. `true` adds columns and applies
    /// casts Postgres accepts. Dropping a column also needs [`allow_drop_columns`](Self::allow_drop_columns).
    #[must_use]
    pub fn auto_migrate(mut self, enabled: bool) -> Self {
        self.auto_migrate = enabled;
        self
    }

    /// Allows way 1 to drop a column, including a retype Postgres cannot cast.
    ///
    /// Has no effect unless [`auto_migrate`](Self::auto_migrate) is also on. The default is off,
    /// so a projection cannot drop columns of a table by surprise.
    #[must_use]
    pub fn allow_drop_columns(mut self, enabled: bool) -> Self {
        self.allow_drop = enabled;
        self
    }

    /// Reads `TRIAD_PROJECTION_AUTO_MIGRATE`. Unset means off. `1`, `true`, `on`, and `yes` turn
    /// safe column adds on. They do not turn column drops on; that is [`allow_drop_columns`](Self::allow_drop_columns).
    /// `check --against` uses the same switch.
    #[must_use]
    pub fn auto_migrate_from_env(self) -> Self {
        self.auto_migrate(projection_auto_migrate_from_env())
    }

    /// How far this code's version has folded.
    ///
    /// A [`Store::changes`](crate::Store::changes) wake does not carry the row. Live queries
    /// re-run after this position moves; a missed wake still leaves the next query current.
    ///
    /// # Errors
    /// Store failures, or the projection is not registered.
    pub async fn folded_to(&self, name: &str) -> Result<u64, ProjectionError> {
        let projection = self.find(name)?;
        let metas = self.store.projection_metas(name).await?;
        Ok(metas
            .iter()
            .find(|meta| meta.version == projection.version)
            .map(|meta| meta.position)
            .unwrap_or(0))
    }

    async fn warn_stale(&self) {
        for projection in &self.projections {
            if projection.lifecycle == Lifecycle::OnRequest {
                continue;
            }
            match self.stale_versions(projection.name).await {
                Ok(stale) if !stale.is_empty() => {
                    tracing::warn!(
                        projection = projection.name,
                        versions = ?stale,
                        "projection has leftover versions; drop those tables when you are ready"
                    );
                }
                _ => {}
            }
        }
    }

    /// Id stored on the progress row.
    #[must_use]
    pub fn holder(mut self, holder: impl Into<String>) -> Self {
        self.holder = holder.into();
        self
    }

    /// Log records per transaction. Default 200.
    #[must_use]
    pub fn batch_size(mut self, batch: u32) -> Self {
        self.batch = batch.max(1);
        self
    }

    /// How often to poll when [`Store::changes`](crate::Store::changes) is quiet. Default 2 seconds.
    #[must_use]
    pub fn poll_interval(mut self, poll: Duration) -> Self {
        self.poll = poll;
        self
    }

    /// The store.
    pub fn store(&self) -> &S {
        &self.store
    }

    /// Folds every background and inline projection up to the head of the log.
    ///
    /// # Errors
    /// Store failures, or way 1 refused because the table does not match.
    pub async fn catch_up(&self) -> Result<Vec<StepReport>, ProjectionError> {
        let mut reports = Vec::new();
        for projection in &self.projections {
            if projection.lifecycle == Lifecycle::OnRequest {
                continue;
            }
            reports.push(self.drive(projection, false).await?);
        }
        Ok(reports)
    }

    /// One batch of one projection.
    ///
    /// # Errors
    /// The same as [`catch_up`](Self::catch_up), or [`ProjectionError::Unknown`].
    pub async fn step(&self, name: &str) -> Result<StepReport, ProjectionError> {
        let projection = self.find(name)?;
        self.drive(projection, true).await
    }

    /// Holds the lock until [`release`](Self::release). `Ok(false)` means another runner holds it.
    ///
    /// # Errors
    /// Store failures, or the projection is not registered.
    pub async fn acquire(&self, name: &str) -> Result<bool, ProjectionError> {
        let projection = self.find(name)?;
        let plan = self.prepare(projection).await?;
        Ok(self
            .store
            .projection_try_lock(projection.name, plan.version, &self.holder)
            .await?)
    }

    /// Releases a lock taken by [`acquire`](Self::acquire).
    ///
    /// # Errors
    /// Store failures, or the projection is not registered.
    pub async fn release(&self, name: &str) -> Result<(), ProjectionError> {
        let projection = self.find(name)?;
        self.store
            .projection_unlock(projection.name, projection.version, &self.holder)
            .await?;
        Ok(())
    }

    /// Loops until `shutdown` completes. Wakes on the log, and polls slowly as a fallback.
    /// The lock is released when `shutdown` fires. If the process dies, Postgres drops the
    /// session advisory lock with the connection.
    ///
    /// # Errors
    /// Way 1 refused to start. Other store errors are logged and the loop continues.
    pub async fn run(
        &self,
        mut shutdown: impl Future<Output = ()> + Unpin,
    ) -> Result<(), ProjectionError> {
        self.warn_stale().await;
        let mut changes = self.store.changes();
        loop {
            if let Err(error) = self.catch_up().await {
                match &error {
                    ProjectionError::MigrationBlocked { .. } => return Err(error),
                    other => tracing::warn!(error = %other, "projection pass failed"),
                }
            }
            tokio::select! {
                biased;
                () = &mut shutdown => {
                    for projection in &self.projections {
                        if projection.lifecycle == Lifecycle::Background {
                            let _ = self.release(projection.name).await;
                        }
                    }
                    return Ok(());
                }
                () = wait_for_change(&mut changes) => {}
                () = tokio::time::sleep(self.poll) => {}
            }
        }
    }

    /// Rows of the version reads currently use.
    ///
    /// # Errors
    /// Store failures, or the projection is not registered.
    pub async fn rows(&self, name: &str) -> Result<Vec<(String, Value)>, ProjectionError> {
        let projection = self.find(name)?;
        rows_of(
            &self.store,
            projection,
            &self.declarations,
            None,
            &Map::new(),
        )
        .await
        .map_err(|error| match error {
            QueryExecError::Projection(error) => error,
            other => ProjectionError::Message(other.to_string()),
        })
    }

    /// Failed and queued events for the version this code writes.
    ///
    /// # Errors
    /// Store failures, or the projection is not registered.
    pub async fn list_set_aside(&self, name: &str) -> Result<Vec<AsideEvent>, ProjectionError> {
        let projection = self.find(name)?;
        let mut aside = self
            .store
            .projection_aside(name, projection.version)
            .await?;
        aside.retain(|event| event.status != AsideStatus::Dropped);
        Ok(aside)
    }

    /// Tries the failed event at `position` again, then the events queued behind it.
    ///
    /// # Errors
    /// Store failures. The event stays set aside when `apply` fails again.
    pub async fn retry_set_aside(&self, name: &str, position: u64) -> Result<(), ProjectionError> {
        self.resolve_aside(name, position, false).await
    }

    /// Drops the failed event and then tries the events queued behind it.
    ///
    /// # Errors
    /// Store failures.
    pub async fn drop_set_aside(&self, name: &str, position: u64) -> Result<(), ProjectionError> {
        self.resolve_aside(name, position, true).await
    }

    /// Position, lag, holder and set-aside count for every stored version.
    ///
    /// # Errors
    /// Store failures.
    pub async fn statuses(&self) -> Result<Vec<ProjectionView>, ProjectionError> {
        let head = self.store.log_head().await.unwrap_or(0);
        let metas = if self.store.projections_enabled() {
            self.store.projection_statuses().await?
        } else {
            Vec::new()
        };
        let mut views = Vec::new();
        for meta in metas {
            let aside = self
                .store
                .projection_aside(&meta.name, meta.version)
                .await
                .unwrap_or_default();
            views.push(ProjectionView {
                name: meta.name.clone(),
                version: meta.version,
                active: meta.active,
                position: meta.position,
                head,
                lag: head.saturating_sub(meta.position),
                holder: meta.holder.clone(),
                set_aside: aside
                    .iter()
                    .filter(|event| event.status != AsideStatus::Dropped)
                    .count(),
                storage: meta.storage.clone(),
            });
        }
        Ok(views)
    }

    /// Versions stored beside the one this code writes. Drop those tables when you are ready.
    ///
    /// # Errors
    /// Store failures, or the projection is not registered.
    pub async fn stale_versions(&self, name: &str) -> Result<Vec<u32>, ProjectionError> {
        let projection = self.find(name)?;
        let metas = self.store.projection_metas(name).await?;
        Ok(older_versions(projection.version, &metas))
    }

    /// Runs a declared query.
    ///
    /// # Errors
    /// Unknown query, not found, or a store failure.
    pub async fn query(&self, name: &str, params: &Value) -> Result<Value, QueryExecError> {
        execute_query(
            &self.store,
            &self.projections,
            &self.queries,
            &self.declarations,
            name,
            params,
        )
        .await
    }

    fn find(&self, name: &str) -> Result<&ErasedProjection, ProjectionError> {
        self.projections
            .iter()
            .find(|projection| projection.name == name)
            .ok_or_else(|| ProjectionError::Unknown(name.to_owned()))
    }

    async fn drive(
        &self,
        projection: &ErasedProjection,
        one_batch: bool,
    ) -> Result<StepReport, ProjectionError> {
        let guard = if projection.lifecycle == Lifecycle::Background {
            match self.hold(projection).await? {
                Some(guard) => guard,
                None => return self.not_leader(projection).await,
            }
        } else {
            // On-request projections are not driven. Inline is rejected at registration.
            return self.not_leader(projection).await;
        };
        let result = self.work(projection, one_batch).await;
        guard.release().await;
        result
    }

    async fn hold(
        &self,
        projection: &ErasedProjection,
    ) -> Result<Option<Hold<S>>, ProjectionError> {
        let held = self
            .store
            .projection_try_lock(projection.name, projection.version, &self.holder)
            .await?;
        if !held {
            return Ok(None);
        }
        Ok(Some(Hold {
            store: self.store.clone(),
            name: projection.name.to_owned(),
            version: projection.version,
            holder: self.holder.clone(),
            released: false,
        }))
    }

    async fn not_leader(
        &self,
        projection: &ErasedProjection,
    ) -> Result<StepReport, ProjectionError> {
        let metas = self.store.projection_metas(projection.name).await?;
        let meta = metas.iter().find(|meta| meta.version == projection.version);
        let head = self.store.log_head().await.unwrap_or(0);
        let position = meta.map(|meta| meta.position).unwrap_or(0);
        Ok(StepReport {
            name: projection.name.to_owned(),
            version: projection.version,
            position,
            applied: 0,
            leader: false,
            active: meta.is_some_and(|meta| meta.active),
            lag: head.saturating_sub(position),
        })
    }

    async fn work(
        &self,
        projection: &ErasedProjection,
        one_batch: bool,
    ) -> Result<StepReport, ProjectionError> {
        let plan = self.prepare(projection).await?;
        self.batches(projection, &plan, one_batch).await
    }

    async fn report(
        &self,
        projection: &ErasedProjection,
        plan: &Plan,
        applied: u32,
        leader: bool,
    ) -> Result<StepReport, ProjectionError> {
        let metas = self.store.projection_metas(projection.name).await?;
        let meta = metas.iter().find(|meta| meta.version == plan.version);
        let head = self.store.log_head().await.unwrap_or(0);
        let position = meta.map(|meta| meta.position).unwrap_or(0);
        Ok(StepReport {
            name: projection.name.to_owned(),
            version: plan.version,
            position,
            applied,
            leader,
            active: meta.is_some_and(|meta| meta.active),
            lag: head.saturating_sub(position),
        })
    }

    async fn prepare(&self, projection: &ErasedProjection) -> Result<Plan, ProjectionError> {
        if projection.lifecycle != Lifecycle::OnRequest && !self.store.projections_enabled() {
            return Err(ProjectionError::Store(StoreError::Backend(
                "this store cannot persist projections".into(),
            )));
        }
        let cache_key = format!(
            "{}:{}:{}",
            projection.name, projection.version, projection.schema_hash
        );
        if let Some(plan) = self
            .prepared
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .get(&cache_key)
            .cloned()
        {
            return Ok(plan);
        }
        let columns = if projection.storage.table_name().is_some() {
            schema_columns(&projection.row_schema).map_err(ProjectionError::Message)?
        } else {
            Vec::new()
        };
        let metas = self.store.projection_metas(projection.name).await?;
        let active = metas.iter().find(|meta| meta.active).cloned();
        let code = projection.version;
        if let Some(active) = &active {
            if active.version > code {
                return Err(ProjectionError::Message(format!(
                    "projection `{}` is at version {} in the store and this code is version {code}; it will not start",
                    projection.name, active.version
                )));
            }
        }
        let table = projection
            .storage
            .table_name()
            .map(|base| versioned_table(base, code));
        let mut migrated = false;
        let mode = match (self.auto_migrate, self.allow_drop) {
            (false, _) => TableMigrate::Off,
            (true, false) => TableMigrate::Extend,
            (true, true) => TableMigrate::Destructive,
        };
        if let Some(table) = &table {
            match self
                .store
                .projection_prepare_table(table, &columns, mode)
                .await?
            {
                PrepareOutcome::Blocked { sql } => {
                    return Err(blocked(projection, &sql));
                }
                PrepareOutcome::Migrated { .. } => migrated = true,
                PrepareOutcome::Created | PrepareOutcome::Unchanged => {}
            }
        }
        let same = active.as_ref().is_some_and(|meta| meta.version == code);
        let hash_changed = active
            .as_ref()
            .is_some_and(|meta| meta.version == code && meta.schema_hash != projection.schema_hash);
        if same && (hash_changed || migrated) {
            if !self.auto_migrate {
                let note = if table.is_some() {
                    "-- the table does not match the row type; way 1 would alter it and replay the log"
                } else {
                    "-- the shared JSON table does not change; way 1 would replay the rows"
                };
                return Err(blocked(projection, &[note.to_owned()]));
            }
            self.store
                .projection_reset(
                    projection.name,
                    code,
                    table.as_deref(),
                    &projection.schema_hash,
                )
                .await?;
        }
        let building = active.as_ref().is_some_and(|meta| meta.version < code);
        if !metas.iter().any(|meta| meta.version == code) {
            // Insert only. A second replica that loses the race must not rewind `position`.
            self.store
                .projection_upsert_meta(&ProjectionMeta {
                    name: projection.name.to_owned(),
                    version: code,
                    active: active.is_none(),
                    schema_hash: projection.schema_hash.clone(),
                    storage: projection.storage.label(),
                    holder: Some(self.holder.clone()),
                    position: 0,
                })
                .await?;
        }
        let plan = Plan {
            version: code,
            building,
            table,
            columns,
        };
        self.prepared
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .insert(cache_key, plan.clone());
        Ok(plan)
    }

    async fn batches(
        &self,
        projection: &ErasedProjection,
        plan: &Plan,
        one_batch: bool,
    ) -> Result<StepReport, ProjectionError> {
        let mut applied = 0u32;
        loop {
            let metas = self.store.projection_metas(projection.name).await?;
            let position = metas
                .iter()
                .find(|meta| meta.version == plan.version)
                .map(|meta| meta.position)
                .unwrap_or(0);
            // An empty page while a log hole is open is not the head. Wait and read again
            // so a committed event past the hole is not skipped.
            let records = read_page(&self.store, position, self.batch).await?;
            let head = self.store.log_head().await?;
            if records.is_empty() {
                if plan.building
                    && position >= head
                    && !failed_aside(&self.store, projection, plan).await?
                {
                    switch(&self.store, projection, plan, position, &self.holder).await?;
                }
                break;
            }
            let span = tracing::info_span!(
                "triad.projection",
                projection = projection.name,
                version = plan.version,
                from = position,
                to = tracing::field::Empty,
                applied = tracing::field::Empty,
                set_aside = tracing::field::Empty,
                outcome = tracing::field::Empty,
            );
            let commit = match fold_batch(
                &self.store,
                projection,
                plan,
                position,
                &records,
                head,
                &self.declarations,
                &self.holder,
            )
            .instrument(span.clone())
            .await
            {
                Ok(commit) => commit,
                Err(error) => {
                    record_batch(&span, position, 0, 0, "error");
                    return Err(error);
                }
            };
            let set_aside = commit
                .aside
                .iter()
                .filter(|event| event.status != AsideStatus::Dropped)
                .count();
            if !self
                .store
                .projection_commit(&commit)
                .instrument(span.clone())
                .await?
            {
                record_batch(&span, position, 0, set_aside, "conflict");
                continue;
            }
            let read = u32::try_from(records.len()).unwrap_or(u32::MAX);
            // Events set aside were read and not folded into a row.
            let folded = read.saturating_sub(u32::try_from(set_aside).unwrap_or(read));
            let outcome = if set_aside > 0 {
                "set_aside"
            } else {
                "applied"
            };
            record_batch(&span, commit.new_position, folded, set_aside, outcome);
            applied += read;
            if one_batch {
                break;
            }
        }
        self.report(projection, plan, applied, true).await
    }

    async fn resolve_aside(
        &self,
        name: &str,
        position: u64,
        drop: bool,
    ) -> Result<(), ProjectionError> {
        let projection = self.find(name)?;
        let plan = self.prepare(projection).await?;
        let mut aside = self.store.projection_aside(name, plan.version).await?;
        let Some(target) = aside
            .iter()
            .find(|event| event.position == position)
            .cloned()
        else {
            return Err(ProjectionError::Message(format!(
                "projection `{name}` has no set-aside event at position {position}"
            )));
        };
        if target.status != AsideStatus::Failed {
            return Err(ProjectionError::Message(format!(
                "position {position} is not the failed event of its stream"
            )));
        }
        aside.retain(|event| {
            event.aggregate == target.aggregate
                && event.stream_id == target.stream_id
                && event.status != AsideStatus::Dropped
        });
        aside.sort_by_key(|event| event.position);
        let mut clear = Vec::new();
        let mut replacement = Vec::new();
        let mut changed = false;
        let mut row: Option<Value> = None;
        let mut row_key: Option<String> = None;
        let mut started = false;
        for event in &aside {
            if event.position == target.position {
                started = true;
                if drop {
                    let mut dropped = event.clone();
                    dropped.status = AsideStatus::Dropped;
                    dropped.message = "dropped".to_owned();
                    replacement.push(dropped);
                    clear.push(event.position);
                    continue;
                }
            }
            if !started {
                continue;
            }
            let recorded = match record_of_aside(event, &self.declarations) {
                Ok(recorded) => recorded,
                Err(message) => {
                    let mut failed = event.clone();
                    failed.status = AsideStatus::Failed;
                    failed.message = message;
                    replacement.push(failed);
                    break;
                }
            };
            let key = projection
                .key(&recorded)
                .unwrap_or_else(|| event.stream_id.clone());
            if row_key.as_deref() != Some(key.as_str()) {
                row = self
                    .store
                    .projection_row(name, plan.version, &key, plan.table.as_deref())
                    .await?;
                row_key = Some(key);
            }
            match projection.apply(row.clone(), &recorded) {
                Ok(next) => {
                    row = next;
                    changed = true;
                    clear.push(event.position);
                }
                Err(message) => {
                    let mut failed = event.clone();
                    failed.status = AsideStatus::Failed;
                    failed.message = message;
                    replacement.push(failed);
                    let mut queue = false;
                    for later in &aside {
                        if later.position == event.position {
                            queue = true;
                            continue;
                        }
                        if queue {
                            replacement.push(later.clone());
                        }
                    }
                    break;
                }
            }
        }
        let metas = self.store.projection_metas(name).await?;
        let checkpoint = metas
            .iter()
            .find(|meta| meta.version == plan.version)
            .map(|meta| meta.position)
            .unwrap_or(0);
        let key = row_key.unwrap_or_else(|| target.stream_id.clone());
        let commit = ProjectionCommit {
            name: name.to_owned(),
            version: plan.version,
            expected_position: checkpoint,
            new_position: checkpoint,
            holder: self.holder.clone(),
            storage: projection.storage.label(),
            schema_hash: projection.schema_hash.clone(),
            make_active: false,
            // A drop that replays nothing must not delete the row that was already stored.
            rows: if changed {
                vec![(key, row)]
            } else {
                Vec::new()
            },
            table: plan.table.clone(),
            columns: plan.columns.clone(),
            aside: replacement,
            clear_aside: clear,
        };
        let _ = self.store.projection_commit(&commit).await?;
        Ok(())
    }
}

fn blocked(projection: &ErasedProjection, sql: &[String]) -> ProjectionError {
    let body = if sql.is_empty() {
        "-- no column change".to_owned()
    } else {
        sql.join("\n")
    };
    ProjectionError::MigrationBlocked {
        projection: projection.name.to_owned(),
        sql: format!(
            "{body}\n-- way 1 would then replay the log. Bump VERSION for a side-by-side rebuild, or set TRIAD_PROJECTION_AUTO_MIGRATE=1."
        ),
    }
}

async fn failed_aside<S: Store>(
    store: &S,
    projection: &ErasedProjection,
    plan: &Plan,
) -> Result<bool, ProjectionError> {
    let aside = store
        .projection_aside(projection.name, plan.version)
        .await?;
    Ok(aside
        .iter()
        .any(|event| event.status == AsideStatus::Failed))
}

async fn switch<S: Store>(
    store: &S,
    projection: &ErasedProjection,
    plan: &Plan,
    position: u64,
    holder: &str,
) -> Result<(), ProjectionError> {
    let commit = ProjectionCommit {
        name: projection.name.to_owned(),
        version: plan.version,
        expected_position: position,
        new_position: position,
        holder: holder.to_owned(),
        storage: projection.storage.label(),
        schema_hash: projection.schema_hash.clone(),
        make_active: true,
        rows: Vec::new(),
        table: plan.table.clone(),
        columns: plan.columns.clone(),
        aside: Vec::new(),
        clear_aside: Vec::new(),
    };
    let _ = store.projection_commit(&commit).await?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn fold_batch<S: Store>(
    store: &S,
    projection: &ErasedProjection,
    plan: &Plan,
    position: u64,
    records: &[LogRecord],
    head: u64,
    declarations: &HashMap<String, Declaration>,
    holder: &str,
) -> Result<ProjectionCommit, ProjectionError> {
    let aside = store
        .projection_aside(projection.name, plan.version)
        .await?;
    let mut paused: BTreeSet<(String, String)> = aside
        .iter()
        .filter(|event| event.status == AsideStatus::Failed)
        .map(|event| (event.aggregate.clone(), event.stream_id.clone()))
        .collect();
    let reads: BTreeSet<&str> = projection.reads.iter().copied().collect();
    let mut cache: BTreeMap<String, Option<Value>> = BTreeMap::new();
    let mut new_aside = Vec::new();
    let mut failed_now = false;
    for record in records {
        let qualified = format!("{}.{}", record.aggregate, record.event_type);
        if !reads.contains(qualified.as_str()) {
            continue;
        }
        let stream = (record.aggregate.clone(), record.stream_id.clone());
        let recorded = match record_of(record, declarations) {
            Ok(recorded) => recorded,
            Err(message) => {
                paused.insert(stream);
                failed_now = true;
                new_aside.push(aside_from(record, &message, AsideStatus::Failed));
                continue;
            }
        };
        if paused.contains(&stream) {
            new_aside.push(aside_from(
                record,
                "queued behind a failed event",
                AsideStatus::Queued,
            ));
            continue;
        }
        let Some(key) = projection.key(&recorded) else {
            continue;
        };
        if !cache.contains_key(&key) {
            let current = store
                .projection_row(projection.name, plan.version, &key, plan.table.as_deref())
                .await?;
            cache.insert(key.clone(), current);
        }
        let current = cache.get(&key).cloned().flatten();
        match projection.apply(current, &recorded) {
            Ok(next) => {
                cache.insert(key, next);
            }
            Err(message) => {
                paused.insert(stream);
                failed_now = true;
                new_aside.push(aside_from(record, &message, AsideStatus::Failed));
            }
        }
    }
    let last = records
        .last()
        .map(|record| record.position)
        .unwrap_or(position);
    let still_failed = failed_now
        || aside
            .iter()
            .any(|event| event.status == AsideStatus::Failed);
    Ok(ProjectionCommit {
        name: projection.name.to_owned(),
        version: plan.version,
        expected_position: position,
        new_position: last,
        holder: holder.to_owned(),
        storage: projection.storage.label(),
        schema_hash: projection.schema_hash.clone(),
        make_active: plan.building && last >= head && !still_failed,
        rows: cache.into_iter().collect(),
        table: plan.table.clone(),
        columns: plan.columns.clone(),
        aside: new_aside,
        clear_aside: Vec::new(),
    })
}

/// Runs a declared query against stored rows, or against the log when the projection is on request.
///
/// # Errors
/// Unknown name, not found, or a store failure.
pub async fn execute_query<S: Store>(
    store: &S,
    projections: &[ErasedProjection],
    queries: &[QueryDecl],
    declarations: &HashMap<String, Declaration>,
    name: &str,
    params: &Value,
) -> Result<Value, QueryExecError> {
    let query = queries
        .iter()
        .find(|query| query.name() == name)
        .ok_or_else(|| QueryExecError::Unknown(name.to_owned()))?;
    let projection = projections
        .iter()
        .find(|projection| projection.name == query.projection())
        .ok_or_else(|| QueryExecError::Unknown(query.projection().to_owned()))?;
    let object = params.as_object().cloned().unwrap_or_default();
    for param in query.params() {
        if param.required && !object.contains_key(param.name) {
            return Err(QueryExecError::Message(format!(
                "missing parameter `{}`",
                param.name
            )));
        }
    }
    // The active rows are still the previous version's JSON. Decoding them as this code's row
    // type is what turns a renamed field into HTTP 400, so the query waits until cutover.
    if projection.lifecycle != Lifecycle::OnRequest {
        let metas = store
            .projection_metas(projection.name)
            .await
            .map_err(ProjectionError::from)?;
        if let Some(active) = metas.iter().find(|meta| meta.active) {
            if active.schema_hash != projection.schema_hash {
                return Err(QueryExecError::Rebuilding {
                    projection: projection.name.to_owned(),
                    active_version: active.version,
                });
            }
        }
    }
    let rows = rows_of(
        store,
        projection,
        declarations,
        query.by_key_name(),
        &object,
    )
    .await?;
    let map: BTreeMap<String, Value> = rows.into_iter().collect();
    match query.select_rows(&map, &object) {
        Ok(value) => Ok(value),
        Err(QueryError::NotFound) => Err(QueryExecError::NotFound),
        Err(QueryError::Message(message)) => Err(QueryExecError::Message(message)),
    }
}

async fn rows_of<S: Store>(
    store: &S,
    projection: &ErasedProjection,
    declarations: &HashMap<String, Declaration>,
    key_param: Option<&str>,
    params: &Map<String, Value>,
) -> Result<Vec<(String, Value)>, QueryExecError> {
    if projection.lifecycle == Lifecycle::OnRequest {
        let events = read_log(store).await.map_err(ProjectionError::from)?;
        let recorded = record_log(&events, declarations);
        return fold_values(projection, &recorded).map_err(QueryExecError::Message);
    }
    let metas = store
        .projection_metas(projection.name)
        .await
        .map_err(ProjectionError::from)?;
    let Some(active) = metas.iter().find(|meta| meta.active) else {
        return Ok(Vec::new());
    };
    let table = projection
        .storage
        .table_name()
        .map(|base| versioned_table(base, active.version));
    if let Some(param) = key_param {
        let Some(key) = params.get(param).and_then(Value::as_str) else {
            return Err(QueryExecError::Message(format!(
                "missing key parameter `{param}`"
            )));
        };
        let row = store
            .projection_row(projection.name, active.version, key, table.as_deref())
            .await
            .map_err(ProjectionError::from)?;
        return Ok(row.into_iter().map(|doc| (key.to_owned(), doc)).collect());
    }
    Ok(store
        .projection_rows(projection.name, active.version, table.as_deref())
        .await
        .map_err(ProjectionError::from)?)
}

/// One page of the log. An empty page while [`Store::waiting_position`] is set is not the end:
/// a committed row may sit past an open hole, so this waits until that hole moves.
async fn read_page<S: Store>(
    store: &S,
    after: u64,
    limit: u32,
) -> Result<Vec<LogRecord>, StoreError> {
    loop {
        let page = store.read_all(after, limit).await?;
        if page.is_empty() && store.waiting_position().is_some() {
            tokio::time::sleep(Duration::from_millis(50)).await;
            continue;
        }
        return Ok(page);
    }
}

async fn read_log<S: Store>(store: &S) -> Result<Vec<LogRecord>, StoreError> {
    let mut after = 0u64;
    let mut all = Vec::new();
    // A hard cap so an on-request query cannot load an unbounded log. Waiting on a hole
    // does not count toward it.
    loop {
        let page = read_page(store, after, 500).await?;
        if page.is_empty() {
            return Ok(all);
        }
        let full = page.len() == 500;
        after = page.last().map(|record| record.position).unwrap_or(after);
        all.extend(page);
        if all.len() > 10_000 {
            return Err(StoreError::Backend(
                "on-request query stopped after 10000 events; store the projection instead".into(),
            ));
        }
        if !full {
            // The page stopped early because of a hole. The next read waits, then continues.
            if store.waiting_position().is_some() {
                continue;
            }
            return Ok(all);
        }
    }
}

fn record_log(
    records: &[LogRecord],
    declarations: &HashMap<String, Declaration>,
) -> Vec<RecordedEvent> {
    records
        .iter()
        .map(|record| match record_of(record, declarations) {
            Ok(recorded) => recorded,
            Err(error) => {
                tracing::warn!(
                    aggregate = %record.aggregate,
                    event = %record.event_type,
                    %error,
                    "projection saw an event it could not upcast; folding the stored payload"
                );
                raw_record(record)
            }
        })
        .collect()
}

fn fold_values(
    projection: &ErasedProjection,
    events: &[RecordedEvent],
) -> Result<Vec<(String, Value)>, String> {
    let mut rows: BTreeMap<String, Value> = BTreeMap::new();
    for event in events {
        let qualified = format!("{}.{}", event.aggregate, event.event_type);
        if !projection.reads.iter().any(|read| *read == qualified) {
            continue;
        }
        let Some(key) = projection.key(event) else {
            continue;
        };
        let current = rows.remove(&key);
        match projection.apply(current, event) {
            Ok(Some(next)) => {
                rows.insert(key, next);
            }
            Ok(None) => {}
            Err(error) => {
                return Err(format!(
                    "projection `{}` failed on {} event {} at position {}: {error}",
                    projection.name, event.aggregate, event.event_type, event.position
                ));
            }
        }
    }
    Ok(rows.into_iter().collect())
}

fn record_of(
    record: &LogRecord,
    declarations: &HashMap<String, Declaration>,
) -> Result<RecordedEvent, String> {
    let payload = if let Some(declaration) = declarations.get(&record.aggregate) {
        triad_core::apply_upcasters(
            declaration,
            &record.event_type,
            record.schema_version,
            record.payload.clone(),
        )
        .unwrap_or_else(|_| record.payload.clone())
    } else {
        record.payload.clone()
    };
    Ok(raw_with(record, payload))
}

fn raw_record(record: &LogRecord) -> RecordedEvent {
    raw_with(record, record.payload.clone())
}

fn raw_with(record: &LogRecord, payload: Value) -> RecordedEvent {
    RecordedEvent {
        position: record.position,
        event_id: record.event_id.clone(),
        aggregate: record.aggregate.clone(),
        stream_id: record.stream_id.clone(),
        stream_version: record.stream_version,
        schema_version: record.schema_version,
        event_type: record.event_type.clone(),
        payload,
        actor: record.meta.actor.clone(),
        tenant: record.meta.tenant.clone(),
        correlation_id: record.meta.correlation_id.clone(),
        causation_id: record.meta.causation_id.clone(),
    }
}

fn record_of_aside(
    event: &AsideEvent,
    declarations: &HashMap<String, Declaration>,
) -> Result<RecordedEvent, String> {
    let record = LogRecord {
        position: event.position,
        event_id: event.event_id.clone(),
        aggregate: event.aggregate.clone(),
        stream_id: event.stream_id.clone(),
        stream_version: event.stream_version,
        schema_version: event.schema_version,
        event_type: event.event_type.clone(),
        payload: event.payload.clone(),
        meta: crate::EventMeta {
            actor: event.actor.clone(),
            tenant: event.tenant.clone(),
            correlation_id: event.correlation_id.clone(),
            causation_id: event.causation_id.clone(),
        },
        recorded_at_ms: 0,
    };
    record_of(&record, declarations)
}

fn aside_from(record: &LogRecord, message: &str, status: AsideStatus) -> AsideEvent {
    AsideEvent {
        position: record.position,
        aggregate: record.aggregate.clone(),
        stream_id: record.stream_id.clone(),
        event_id: record.event_id.clone(),
        event_type: record.event_type.clone(),
        schema_version: record.schema_version,
        stream_version: record.stream_version,
        payload: record.payload.clone(),
        actor: record.meta.actor.clone(),
        tenant: record.meta.tenant.clone(),
        correlation_id: record.meta.correlation_id.clone(),
        causation_id: record.meta.causation_id.clone(),
        message: message.to_owned(),
        status,
    }
}

fn record_batch(
    span: &tracing::Span,
    to: u64,
    applied: u32,
    set_aside: usize,
    outcome: &'static str,
) {
    span.record("to", to);
    span.record("applied", applied);
    span.record("set_aside", u64::try_from(set_aside).unwrap_or(u64::MAX));
    span.record("outcome", outcome);
}

/// Versions stored beside this code that are older than `code_version`.
///
/// A newer version is a rebuild this process has not caught up to. It is not leftover, and
/// dropping its table would throw away the rows being built.
pub fn older_versions(code_version: u32, metas: &[ProjectionMeta]) -> Vec<u32> {
    metas
        .iter()
        .map(|meta| meta.version)
        .filter(|version| *version < code_version)
        .collect()
}

fn projection_auto_migrate_from_env() -> bool {
    let value = std::env::var("TRIAD_PROJECTION_AUTO_MIGRATE").ok();
    triad_core::projection_auto_migrate_enabled(value.as_deref())
}

/// SQL way 1 would run to turn `have` into `want`.
pub fn migration_sql(table: &str, have: &[ColumnDef], want: &[ColumnDef]) -> Vec<String> {
    let changes = diff_columns(have, want);
    let mut sql = Vec::new();
    if looks_like_rename(&changes) {
        sql.push(
            "-- a renamed field is a drop plus an add; a diff cannot tell a rename apart"
                .to_owned(),
        );
    }
    sql.extend(change_sql(table, &changes));
    sql
}

/// A borrowed store, so the runtime can fold inline projections without taking the store.
fn default_holder() -> String {
    let host = std::env::var("HOSTNAME").unwrap_or_else(|_| "local".into());
    format!("{host}:{}", std::process::id())
}

async fn wait_for_change(changes: &mut Option<tokio::sync::watch::Receiver<u64>>) {
    if let Some(receiver) = changes.as_mut() {
        let _ = receiver.changed().await;
    } else {
        std::future::pending::<()>().await;
    }
}
