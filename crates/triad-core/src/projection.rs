//! Declared projections: a pure fold from events to one row per key.
//!
//! A projection does no IO and reads no clock. The runner (in `triad-runtime`) is what stores
//! the rows. Scenarios fold the events in memory and compare the rows, so `check` needs no
//! database.

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, Location, catch_unwind};

use schemars::JsonSchema;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::catalog::{Catalog, fnv1a_canonical};
use crate::check::{Violation, ViolationKind};
use crate::scenario::ScenarioResult;
use crate::schema::schema_for;

/// How a registered projection is kept up to date.
///
/// Chosen at [`App::projection`](crate::App::projection), not on the type, so the same fold can
/// be inline in one app and background in another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lifecycle {
    /// The row is updated before the command that wrote the event returns.
    Inline,
    /// A background runner applies events after they commit.
    Background,
    /// Nothing is stored. A query folds the log when it is called.
    OnRequest,
}

/// Where the rows live.
///
/// `Document` (the default) is one shared JSON table created by `migrate()`. `Table` is a table
/// triad-rs creates from the row type the first time the projection runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectionStorage {
    /// Rows in `triad_projection_rows`, one JSON document per key.
    Document,
    /// A table named `name`, one column per field of the row type.
    Table {
        /// SQL table name: a lowercase identifier, at most 50 characters.
        name: &'static str,
    },
}

impl ProjectionStorage {
    /// The base table name, when this projection has its own table.
    pub fn table_name(self) -> Option<&'static str> {
        match self {
            Self::Document => None,
            Self::Table { name } => Some(name),
        }
    }

    /// `document`, or `table:<name>`, for catalogs and the projection meta row.
    pub fn label(self) -> String {
        match self {
            Self::Document => "document".to_owned(),
            Self::Table { name } => format!("table:{name}"),
        }
    }
}

/// One stored event as a projection sees it.
///
/// The payload is the upcast JSON (`{"Deposited": {..}}`). Scenarios build these from the
/// events they are given; the runner builds them from the log.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordedEvent {
    /// 1-based position in the global log. Scenarios number the given events from 1.
    pub position: u64,
    /// Stable id of this event.
    pub event_id: String,
    /// Aggregate name.
    pub aggregate: String,
    /// Aggregate instance id.
    pub stream_id: String,
    /// 1-based position of this event in its stream.
    pub stream_version: u64,
    /// Schema version of `payload` after upcasting. Scenarios use 1.
    pub schema_version: u32,
    /// Variant name (the external tag of `payload`).
    pub event_type: String,
    /// Externally tagged event JSON.
    pub payload: Value,
    /// Actor stored with the event, when there was one.
    pub actor: Option<String>,
    /// Tenant stored with the event, when there was one.
    pub tenant: Option<String>,
    /// Correlation id stored with the event, when there was one.
    pub correlation_id: Option<String>,
    /// Causation id stored with the event, when there was one.
    pub causation_id: Option<String>,
}

/// A pure fold from events to at most one row per key.
///
/// `apply` returns `Ok(None)` to delete the row and `Err` when this event cannot be folded.
/// The runner sets an `Err` (or a panic) aside for that stream and keeps going. A panic in a
/// scenario fails the scenario.
pub trait Projection:
    Clone + PartialEq + Serialize + DeserializeOwned + JsonSchema + Send + Sync + 'static
{
    /// Catalog name. Unique in the app.
    const NAME: &'static str;
    /// Bump this to rebuild beside the current rows and switch when the new rows have caught up
    /// (way 2). Leaving it unchanged and changing the row type alters the table in place, then
    /// replays (way 1), unless automatic changes are turned off.
    const VERSION: u32 = 1;

    /// One-line explanation. Empty is allowed.
    fn doc() -> &'static str {
        ""
    }

    /// Where the rows are stored. The default is the shared JSON table.
    fn storage() -> ProjectionStorage {
        ProjectionStorage::Document
    }

    /// Events this projection folds, as `Aggregate.Event` (`Account.Deposited`).
    ///
    /// The catalog lists them. The gate warns when one never appears in a scenario.
    fn reads() -> &'static [&'static str];

    /// Which row an event updates. `None` leaves every row unchanged.
    ///
    /// Set-aside is per stream. A fold that is not commutative across streams is only correct
    /// when this key is the stream id: the runner replays one stream's failed events without
    /// the other streams' events in between.
    fn key(record: &RecordedEvent) -> Option<String>;

    /// Folds one event into the row. `Ok(None)` deletes it.
    ///
    /// # Errors
    ///
    /// Return an error when this event cannot be applied. The runner sets that stream aside.
    fn apply(row: Option<Self>, record: &RecordedEvent) -> Result<Option<Self>, String>;

    /// Examples: given these events, the row looks like this. At least one.
    fn scenarios() -> Vec<ProjectionScenario<Self>>;
}

/// An event handed to a projection scenario. Built by [`ProjectionScenario::given`].
#[derive(Clone, Debug)]
pub struct GivenEvent {
    /// Aggregate name.
    pub aggregate: String,
    /// Stream id.
    pub stream_id: String,
    /// Externally tagged event JSON.
    pub payload: Value,
    /// Schema version written on the scenario event. Default 1.
    pub schema_version: u32,
}

/// Numbers scenario events the way the log would: positions from 1, stream versions per stream.
pub fn record_given(events: &[GivenEvent]) -> Vec<RecordedEvent> {
    let mut seen: BTreeMap<(String, String), u64> = BTreeMap::new();
    events
        .iter()
        .enumerate()
        .map(|(index, event)| {
            let stream = seen
                .entry((event.aggregate.clone(), event.stream_id.clone()))
                .or_insert(0);
            *stream += 1;
            RecordedEvent {
                position: index as u64 + 1,
                event_id: format!("scenario-{}", index + 1),
                aggregate: event.aggregate.clone(),
                stream_id: event.stream_id.clone(),
                stream_version: *stream,
                schema_version: event.schema_version,
                event_type: event_type(&event.payload),
                payload: event.payload.clone(),
                actor: None,
                tenant: None,
                correlation_id: None,
                causation_id: None,
            }
        })
        .collect()
}

fn event_type(payload: &Value) -> String {
    payload
        .as_object()
        .and_then(|object| object.keys().next().cloned())
        .unwrap_or_default()
}

/// Folds every event. The first `apply` error (or a row that will not deserialize) stops the fold.
///
/// # Errors
///
/// The first `apply` error, or a panic message.
pub fn fold_projection<P: Projection>(
    events: &[RecordedEvent],
) -> Result<BTreeMap<String, P>, String> {
    let mut rows: BTreeMap<String, P> = BTreeMap::new();
    for event in events {
        let Some(key) = P::key(event) else {
            continue;
        };
        let current = rows.remove(&key);
        let next = match catch_unwind(AssertUnwindSafe(|| P::apply(current, event))) {
            Ok(Ok(row)) => row,
            Ok(Err(error)) => return Err(error),
            Err(payload) => return Err(panic_message(payload.as_ref())),
        };
        if let Some(row) = next {
            rows.insert(key, row);
        }
    }
    Ok(rows)
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "panic with a non-string payload".to_owned())
}

/// One column of a projection table, derived from the row's JSON Schema.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnDef {
    /// Column name. A safe SQL identifier, never a `triad_` name.
    pub name: String,
    /// `text`, `bigint`, `double precision`, `boolean`, or `jsonb`.
    pub sql_type: String,
    /// `true` when the field is not in the schema's `required` list.
    pub nullable: bool,
}

/// What to do to one column so the table matches the row type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColumnChange {
    /// The field is new.
    Add(ColumnDef),
    /// The field is gone. A rename looks like this plus an [`Add`](Self::Add): a diff cannot
    /// tell them apart.
    Drop {
        /// Column name.
        name: String,
    },
    /// The field's SQL type changed.
    Retype {
        /// Column name.
        name: String,
        /// Type currently in the table.
        from: String,
        /// Type the row schema asks for.
        to: String,
    },
}

/// Columns of an object schema. Nested objects and arrays become `jsonb`.
///
/// # Errors
///
/// The schema is not an object, or a property name is not a safe SQL identifier.
pub fn schema_columns(schema: &Value) -> Result<Vec<ColumnDef>, String> {
    let properties = schema
        .get("properties")
        .and_then(Value::as_object)
        .ok_or("a projection table needs a row type whose schema is a JSON object")?;
    let required: BTreeSet<&str> = schema
        .get("required")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut columns = Vec::new();
    for (name, property) in properties {
        if !is_safe_ident(name) || name.starts_with("triad_") {
            return Err(format!(
                "field `{name}` cannot be a SQL column; use a lowercase identifier that does not start with triad_"
            ));
        }
        columns.push(ColumnDef {
            name: name.clone(),
            sql_type: sql_type_of(property),
            nullable: !required.contains(name.as_str()),
        });
    }
    columns.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(columns)
}

fn sql_type_of(schema: &Value) -> String {
    let schema = non_null(schema);
    let type_name = schema.get("type").and_then(Value::as_str).or_else(|| {
        schema
            .get("type")
            .and_then(Value::as_array)
            .and_then(|items| {
                items
                    .iter()
                    .find_map(|item| item.as_str().filter(|t| *t != "null"))
            })
    });
    match type_name {
        Some("string") => "text".to_owned(),
        Some("integer") => "bigint".to_owned(),
        Some("number") => "double precision".to_owned(),
        Some("boolean") => "boolean".to_owned(),
        _ => "jsonb".to_owned(),
    }
}

fn non_null(schema: &Value) -> &Value {
    if let Some(options) = schema.get("anyOf").and_then(Value::as_array) {
        if let Some(found) = options
            .iter()
            .find(|option| option.get("type").and_then(Value::as_str) != Some("null"))
        {
            return found;
        }
    }
    schema
}

/// `true` when `name` can be interpolated into SQL as an identifier.
pub fn is_safe_ident(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() || first == '_' => {}
        _ => return false,
    }
    !name.is_empty()
        && name.len() <= 50
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Table name for a projection version. Version 1 keeps the declared name; later versions get
/// a `_vN` suffix so the old table stays.
pub fn versioned_table(base: &str, version: u32) -> String {
    if version <= 1 {
        base.to_owned()
    } else {
        format!("{base}_v{version}")
    }
}

/// The changes that turn `have` into `want`. Order is drops, retypes, then adds.
pub fn diff_columns(have: &[ColumnDef], want: &[ColumnDef]) -> Vec<ColumnChange> {
    let mut changes = Vec::new();
    for column in have {
        if !want.iter().any(|wanted| wanted.name == column.name) {
            changes.push(ColumnChange::Drop {
                name: column.name.clone(),
            });
        }
    }
    for column in want {
        if let Some(existing) = have.iter().find(|had| had.name == column.name) {
            if existing.sql_type != column.sql_type {
                changes.push(ColumnChange::Retype {
                    name: column.name.clone(),
                    from: existing.sql_type.clone(),
                    to: column.sql_type.clone(),
                });
            }
        }
    }
    for column in want {
        if !have.iter().any(|had| had.name == column.name) {
            changes.push(ColumnChange::Add(column.clone()));
        }
    }
    changes
}

/// SQL for [`diff_columns`].
///
/// A retype uses `USING column::type`. Postgres rejects that cast for some pairs (a boolean
/// cannot become a bigint); the runner then drops the column and adds it again. A new column
/// is nullable so existing rows do not block the `ADD COLUMN`; the replay that follows rewrites
/// every row.
pub fn change_sql(table: &str, changes: &[ColumnChange]) -> Vec<String> {
    let mut statements = Vec::new();
    for change in changes {
        match change {
            ColumnChange::Add(column) => {
                statements.push(format!(
                    "ALTER TABLE {table} ADD COLUMN {} {}",
                    column.name, column.sql_type
                ));
            }
            ColumnChange::Drop { name } => {
                statements.push(format!("ALTER TABLE {table} DROP COLUMN {name}"));
            }
            ColumnChange::Retype { name, to, .. } => {
                statements.push(format!(
                    "ALTER TABLE {table} ALTER COLUMN {name} TYPE {to} USING {name}::{to}"
                ));
            }
        }
    }
    statements
}

/// `true` when the diff both drops a column and adds one. A rename looks exactly like that.
pub fn looks_like_rename(changes: &[ColumnChange]) -> bool {
    changes
        .iter()
        .any(|change| matches!(change, ColumnChange::Drop { .. }))
        && changes
            .iter()
            .any(|change| matches!(change, ColumnChange::Add(_)))
}

/// `true` when the value of `TRIAD_PROJECTION_AUTO_MIGRATE` turns way 1 on.
///
/// `1`, `true`, `on`, and `yes` are on. Unset and anything else are off. The caller reads the
/// environment; this crate does not.
#[must_use]
pub fn projection_auto_migrate_enabled(value: Option<&str>) -> bool {
    matches!(value, Some("1" | "true" | "on" | "yes"))
}

/// Warnings (and, when way 1 is off, the SQL it would run) for projections whose row schema
/// changed relative to `previous`.
///
/// A higher [`Projection::VERSION`] is way 2: rebuild beside the old rows, then switch. The
/// same version is way 1: change the table in place and replay. With `auto_migrate` false, way 1
/// does not run; the message includes the SQL and says the projection will not start.
pub fn projection_changes(
    previous: &Catalog,
    current: &Catalog,
    auto_migrate: bool,
) -> Vec<Violation> {
    let mut violations = Vec::new();
    for projection in &current.projections {
        let Some(before) = previous
            .projections
            .iter()
            .find(|candidate| candidate.name == projection.name)
        else {
            continue;
        };
        if before.schema_hash == projection.schema_hash && before.version == projection.version {
            continue;
        }
        let bumped = projection.version > before.version;
        let (way, detail) = if bumped {
            (
                "way 2",
                format!(
                    "version {} -> {} rebuilds beside the current rows and switches reads when the new rows have caught up. The previous table or rows are left in place.",
                    before.version, projection.version
                ),
            )
        } else if projection.version < before.version {
            (
                "way 2",
                format!(
                    "version went from {} back to {}; the runner will not start this projection",
                    before.version, projection.version
                ),
            )
        } else {
            let sql = match (before.storage_table(), projection.storage_table()) {
                (Some(table), Some(_)) => {
                    let have = schema_columns(&before.row_schema).unwrap_or_default();
                    let want = schema_columns(&projection.row_schema).unwrap_or_default();
                    let changes = diff_columns(&have, &want);
                    let mut lines =
                        change_sql(&versioned_table(table, projection.version), &changes);
                    if looks_like_rename(&changes) {
                        lines.insert(
                            0,
                            "-- a renamed field is a drop plus an add; a diff cannot tell a rename apart".to_owned(),
                        );
                    }
                    if lines.is_empty() {
                        "-- no column change; the rows are replayed because the schema hash changed"
                            .to_owned()
                    } else {
                        lines.join("\n")
                    }
                }
                _ => "-- the shared JSON table does not change; the rows are replayed".to_owned(),
            };
            let blocked = if auto_migrate {
                "Way 1 will change the table (if it has one) and replay the log."
            } else {
                "Way 1 is off, so this projection will not start until the table matches or you bump VERSION."
            };
            ("way 1", format!("{blocked}\n{sql}"))
        };
        violations.push(
            Violation::warning(
                ViolationKind::ProjectionRowChanged,
                format!("projection `{}` changed ({way}): {detail}", projection.name),
            )
            .aggregate(&projection.name),
        );
    }
    violations
}

/// A projection as the runner and the gate see it. Built by [`App::projection`](crate::App::projection).
#[derive(Clone)]
pub struct ErasedProjection {
    /// Catalog name.
    pub name: &'static str,
    /// [`Projection::VERSION`].
    pub version: u32,
    /// How it was registered.
    pub lifecycle: Lifecycle,
    /// Where the rows go.
    pub storage: ProjectionStorage,
    /// Explanation.
    pub doc: &'static str,
    /// `Aggregate.Event` names.
    pub reads: &'static [&'static str],
    /// JSON Schema of the row.
    pub row_schema: Value,
    /// Hash of `row_schema`.
    pub schema_hash: String,
    /// `file:line` of the registration.
    pub registered_at: String,
    /// Scenarios as data.
    pub scenarios: Vec<ProjectionScenarioModel>,
    /// `file:line` of each scenario, parallel to `scenarios` before locations are blanked.
    key_fn: fn(&RecordedEvent) -> Option<String>,
    apply_fn: fn(Option<Value>, &RecordedEvent) -> Result<Option<Value>, String>,
    run_fn: fn(&str) -> Vec<ScenarioResult>,
}

impl ErasedProjection {
    pub(crate) fn new<P: Projection>(
        lifecycle: Lifecycle,
        registered_at: &'static Location<'static>,
    ) -> Self {
        let row_schema = schema_for::<P>();
        let scenarios = catch_unwind(AssertUnwindSafe(P::scenarios))
            .unwrap_or_default()
            .iter()
            .map(ProjectionScenario::to_model)
            .collect();
        Self {
            name: P::NAME,
            version: P::VERSION,
            lifecycle,
            storage: P::storage(),
            doc: P::doc(),
            reads: P::reads(),
            schema_hash: fnv1a_canonical(&row_schema),
            row_schema,
            registered_at: format!("{}:{}", registered_at.file(), registered_at.line()),
            scenarios,
            key_fn: key_of::<P>,
            apply_fn: apply_of::<P>,
            run_fn: run_scenarios::<P>,
        }
    }

    /// Which row this event updates.
    pub fn key(&self, record: &RecordedEvent) -> Option<String> {
        (self.key_fn)(record)
    }

    /// Folds one event. The row is JSON so the runner can store it without the row's type.
    ///
    /// # Errors
    ///
    /// `apply` failed, the stored JSON is not the row type, or `apply` panicked.
    pub fn apply(
        &self,
        row: Option<Value>,
        record: &RecordedEvent,
    ) -> Result<Option<Value>, String> {
        (self.apply_fn)(row, record)
    }

    pub(crate) fn run_scenarios(&self, runner: &str) -> Vec<ScenarioResult> {
        (self.run_fn)(runner)
    }

    pub(crate) fn model(&self) -> ProjectionModel {
        ProjectionModel {
            name: self.name.to_owned(),
            doc: self.doc.to_owned(),
            version: self.version,
            lifecycle: self.lifecycle,
            storage: self.storage.label(),
            reads: self.reads.iter().map(|read| (*read).to_owned()).collect(),
            row_schema: self.row_schema.clone(),
            schema_hash: self.schema_hash.clone(),
            scenarios: self.scenarios.clone(),
            registered_at: self.registered_at.clone(),
        }
    }
}

fn key_of<P: Projection>(record: &RecordedEvent) -> Option<String> {
    P::key(record)
}

fn apply_of<P: Projection>(
    row: Option<Value>,
    record: &RecordedEvent,
) -> Result<Option<Value>, String> {
    let typed = match row {
        Some(value) => Some(serde_json::from_value(value).map_err(|err| err.to_string())?),
        None => None,
    };
    match catch_unwind(AssertUnwindSafe(|| P::apply(typed, record))) {
        Ok(Ok(Some(next))) => serde_json::to_value(next)
            .map(Some)
            .map_err(|err| err.to_string()),
        Ok(Ok(None)) => Ok(None),
        Ok(Err(error)) => Err(error),
        Err(payload) => Err(panic_message(payload.as_ref())),
    }
}

fn run_scenarios<P: Projection>(runner: &str) -> Vec<ScenarioResult> {
    let scenarios = match catch_unwind(AssertUnwindSafe(P::scenarios)) {
        Ok(scenarios) => scenarios,
        Err(payload) => {
            return vec![ScenarioResult::panicked(
                P::NAME,
                "<Projection::scenarios()>",
                "",
                &panic_message(payload.as_ref()),
                runner,
            )];
        }
    };
    scenarios
        .iter()
        .map(|scenario| {
            catch_unwind(AssertUnwindSafe(|| scenario.run(runner))).unwrap_or_else(|payload| {
                scenario.panicked(&panic_message(payload.as_ref()), runner)
            })
        })
        .collect()
}

/// A projection in the catalog.
#[derive(Clone, Debug, PartialEq, Serialize, serde::Deserialize)]
pub struct ProjectionModel {
    /// Name.
    pub name: String,
    /// Explanation.
    pub doc: String,
    /// [`Projection::VERSION`].
    pub version: u32,
    /// Inline, background, or on request.
    pub lifecycle: Lifecycle,
    /// `document` or `table:<name>`.
    pub storage: String,
    /// `Aggregate.Event` names.
    pub reads: Vec<String>,
    /// JSON Schema of the row.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub row_schema: Value,
    /// Hash of `row_schema`.
    pub schema_hash: String,
    /// `file:line` of the registration. Blank in a committed catalog.
    pub registered_at: String,
    /// Scenarios.
    pub scenarios: Vec<ProjectionScenarioModel>,
}

impl ProjectionModel {
    /// The declared table name, without a version suffix.
    pub fn storage_table(&self) -> Option<&str> {
        self.storage.strip_prefix("table:")
    }
}

/// A projection scenario as data.
#[derive(Clone, Debug, PartialEq, Serialize, serde::Deserialize)]
pub struct ProjectionScenarioModel {
    /// Name.
    pub name: String,
    /// `file:line`.
    pub source: String,
    /// Given events, externally tagged.
    pub given: Vec<Value>,
    /// Expected rows: `{"key","row"}` or `{"key","absent":true}`.
    pub rows: Vec<Value>,
}

/// Given these events, the row looks like this. Run by `check` with no database.
pub struct ProjectionScenario<P> {
    name: String,
    source: &'static Location<'static>,
    events: Vec<GivenEvent>,
    expect: Vec<(String, Option<P>)>,
    expect_error: bool,
    build_errors: Vec<String>,
}

impl<P: Projection> ProjectionScenario<P> {
    /// Replaces the recorded `file:line`, for builders that start scenarios on the caller's
    /// behalf (blocks), so the catalog points at the app's code.
    #[must_use]
    pub(crate) fn at(mut self, source: &'static Location<'static>) -> Self {
        self.source = source;
        self
    }

    /// Starts a scenario. Records the caller's `file:line`.
    #[track_caller]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            source: Location::caller(),
            events: Vec::new(),
            expect: Vec::new(),
            expect_error: false,
            build_errors: Vec::new(),
        }
    }

    /// Appends one event. `event` is the aggregate's event value (`AccountEvent::Deposited { .. }`).
    #[must_use]
    pub fn given(
        mut self,
        aggregate: impl Into<String>,
        stream_id: impl Into<String>,
        event: impl Serialize,
    ) -> Self {
        match serde_json::to_value(&event) {
            Ok(payload) => self.events.push(GivenEvent {
                aggregate: aggregate.into(),
                stream_id: stream_id.into(),
                payload,
                schema_version: 1,
            }),
            Err(error) => self
                .build_errors
                .push(format!("could not serialize a given event: {error}")),
        }
        self
    }

    /// The row stored at `key` after the events.
    #[must_use]
    pub fn then_row(mut self, key: impl Into<String>, row: P) -> Self {
        self.expect.push((key.into(), Some(row)));
        self
    }

    /// `key` has no row after the events (it was deleted, or never created).
    #[must_use]
    pub fn then_absent(mut self, key: impl Into<String>) -> Self {
        self.expect.push((key.into(), None));
        self
    }

    /// `apply` returns an error for one of the events.
    #[must_use]
    pub fn then_error(mut self) -> Self {
        self.expect_error = true;
        self
    }

    fn to_model(&self) -> ProjectionScenarioModel {
        ProjectionScenarioModel {
            name: self.name.clone(),
            source: format!("{}:{}", self.source.file(), self.source.line()),
            given: self
                .events
                .iter()
                .map(|event| event.payload.clone())
                .collect(),
            rows: self
                .expect
                .iter()
                .map(|(key, row)| match row {
                    Some(row) => json!({ "key": key, "row": row }),
                    None => json!({ "key": key, "absent": true }),
                })
                .collect(),
        }
    }

    fn run(&self, runner: &str) -> ScenarioResult {
        let mut failures = self.build_errors.clone();
        if self.expect.is_empty() && !self.expect_error {
            failures.push(
                "scenario has no expectation; add then_row, then_absent, or then_error".to_owned(),
            );
        }
        if failures.is_empty() {
            let recorded = record_given(&self.events);
            match fold_projection::<P>(&recorded) {
                Ok(_rows) if self.expect_error => {
                    failures.push("expected apply to fail, but it produced rows".to_owned());
                }
                Err(error) if self.expect_error => {
                    let _ = error;
                }
                Err(error) => failures.push(error),
                Ok(rows) => {
                    for (key, expected) in &self.expect {
                        match (rows.get(key), expected) {
                            (Some(actual), Some(expected)) if actual == expected => {}
                            (None, None) => {}
                            (Some(actual), Some(_)) => failures.push(format!(
                                "row `{key}` was {}",
                                serde_json::to_string(actual).unwrap_or_else(|_| "?".to_owned())
                            )),
                            (None, Some(_)) => failures.push(format!("row `{key}` was absent")),
                            (Some(_), None) => failures.push(format!("row `{key}` was present")),
                        }
                    }
                }
            }
        }
        let passed = failures.is_empty();
        ScenarioResult {
            aggregate: P::NAME.to_owned(),
            scenario: self.name.clone(),
            source: format!("{}:{}", self.source.file(), self.source.line()),
            commands: Vec::new(),
            passed,
            failures,
            emitted_events: Vec::new(),
            errors_observed: Vec::new(),
            command_errors: Vec::new(),
            command_emits: Vec::new(),
            failed_step: None,
            context: if passed {
                None
            } else {
                Some(json!({ "next": format!("{runner} check --strict") }))
            },
        }
    }

    fn panicked(&self, message: &str, runner: &str) -> ScenarioResult {
        ScenarioResult::panicked(
            P::NAME,
            &self.name,
            &format!("{}:{}", self.source.file(), self.source.line()),
            message,
            runner,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use serde_json::json;

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    struct Count {
        n: i64,
        label: String,
    }

    impl Projection for Count {
        const NAME: &'static str = "Count";
        fn reads() -> &'static [&'static str] {
            &["Item.Added"]
        }
        fn key(record: &RecordedEvent) -> Option<String> {
            (record.aggregate == "Item").then(|| record.stream_id.clone())
        }
        fn apply(row: Option<Self>, record: &RecordedEvent) -> Result<Option<Self>, String> {
            if record.event_type == "Boom" {
                return Err("boom".to_owned());
            }
            let mut row = row.unwrap_or(Self {
                n: 0,
                label: String::new(),
            });
            if let Some(label) = record
                .payload
                .get("Added")
                .and_then(|body| body.get("label"))
                .and_then(Value::as_str)
            {
                row.label = label.to_owned();
            }
            row.n += 1;
            Ok(Some(row))
        }
        fn scenarios() -> Vec<ProjectionScenario<Self>> {
            vec![Self::scenario_added()]
        }
    }

    impl Count {
        fn scenario_added() -> ProjectionScenario<Self> {
            ProjectionScenario::new("one add")
                .given("Item", "a", json!({ "Added": { "label": "a" } }))
                .then_row(
                    "a",
                    Self {
                        n: 1,
                        label: "a".into(),
                    },
                )
        }
    }

    #[test]
    fn fold_counts_and_a_scenario_passes() {
        let events = record_given(&[GivenEvent {
            aggregate: "Item".into(),
            stream_id: "a".into(),
            payload: json!({ "Added": { "label": "a" } }),
            schema_version: 1,
        }]);
        let rows = fold_projection::<Count>(&events).unwrap();
        assert_eq!(rows["a"].n, 1);
        assert!(Count::scenarios()[0].run("cargo test").passed);
    }

    #[test]
    fn diff_covers_add_drop_retype_and_rename() {
        let have = vec![
            ColumnDef {
                name: "n".into(),
                sql_type: "bigint".into(),
                nullable: false,
            },
            ColumnDef {
                name: "label".into(),
                sql_type: "text".into(),
                nullable: false,
            },
        ];
        let want = vec![
            ColumnDef {
                name: "n".into(),
                sql_type: "text".into(),
                nullable: false,
            },
            ColumnDef {
                name: "title".into(),
                sql_type: "text".into(),
                nullable: true,
            },
        ];
        let changes = diff_columns(&have, &want);
        assert!(looks_like_rename(&changes));
        let sql = change_sql("counts", &changes).join("\n");
        assert!(sql.contains("DROP COLUMN label"));
        assert!(sql.contains("ADD COLUMN title text"));
        assert!(sql.contains("ALTER COLUMN n TYPE text USING n::text"));
    }

    #[test]
    fn schema_columns_use_json_types() {
        let columns = schema_columns(&schema_for::<Count>()).unwrap();
        assert_eq!(
            columns.iter().find(|c| c.name == "n").unwrap().sql_type,
            "bigint"
        );
        assert_eq!(
            columns.iter().find(|c| c.name == "label").unwrap().sql_type,
            "text"
        );
    }

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    struct DocA {
        n: i64,
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    struct DocB {
        n: i64,
        extra: i64,
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    struct DocC {
        n: i64,
        extra: i64,
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    struct Named {
        label: String,
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    struct Renamed {
        title: String,
    }

    impl Projection for DocA {
        const NAME: &'static str = "Shape";
        fn reads() -> &'static [&'static str] {
            &["Item.Added"]
        }
        fn key(record: &RecordedEvent) -> Option<String> {
            Some(record.stream_id.clone())
        }
        fn apply(row: Option<Self>, _: &RecordedEvent) -> Result<Option<Self>, String> {
            Ok(row.or(Some(Self { n: 1 })))
        }
        fn scenarios() -> Vec<ProjectionScenario<Self>> {
            Vec::new()
        }
    }
    impl Projection for DocB {
        const NAME: &'static str = "Shape";
        fn reads() -> &'static [&'static str] {
            &["Item.Added"]
        }
        fn key(record: &RecordedEvent) -> Option<String> {
            Some(record.stream_id.clone())
        }
        fn apply(row: Option<Self>, _: &RecordedEvent) -> Result<Option<Self>, String> {
            Ok(row.or(Some(Self { n: 1, extra: 0 })))
        }
        fn scenarios() -> Vec<ProjectionScenario<Self>> {
            Vec::new()
        }
    }
    impl Projection for DocC {
        const NAME: &'static str = "Shape";
        const VERSION: u32 = 2;
        fn reads() -> &'static [&'static str] {
            &["Item.Added"]
        }
        fn key(record: &RecordedEvent) -> Option<String> {
            Some(record.stream_id.clone())
        }
        fn apply(row: Option<Self>, _: &RecordedEvent) -> Result<Option<Self>, String> {
            Ok(row.or(Some(Self { n: 1, extra: 0 })))
        }
        fn scenarios() -> Vec<ProjectionScenario<Self>> {
            Vec::new()
        }
    }
    impl Projection for Named {
        const NAME: &'static str = "Named";
        fn storage() -> ProjectionStorage {
            ProjectionStorage::Table { name: "named_rows" }
        }
        fn reads() -> &'static [&'static str] {
            &["Item.Added"]
        }
        fn key(record: &RecordedEvent) -> Option<String> {
            Some(record.stream_id.clone())
        }
        fn apply(row: Option<Self>, _: &RecordedEvent) -> Result<Option<Self>, String> {
            Ok(row.or(Some(Self {
                label: String::new(),
            })))
        }
        fn scenarios() -> Vec<ProjectionScenario<Self>> {
            Vec::new()
        }
    }
    impl Projection for Renamed {
        const NAME: &'static str = "Named";
        fn storage() -> ProjectionStorage {
            ProjectionStorage::Table { name: "named_rows" }
        }
        fn reads() -> &'static [&'static str] {
            &["Item.Added"]
        }
        fn key(record: &RecordedEvent) -> Option<String> {
            Some(record.stream_id.clone())
        }
        fn apply(row: Option<Self>, _: &RecordedEvent) -> Result<Option<Self>, String> {
            Ok(row.or(Some(Self {
                title: String::new(),
            })))
        }
        fn scenarios() -> Vec<ProjectionScenario<Self>> {
            Vec::new()
        }
    }

    #[test]
    fn projection_changes_says_which_way_and_calls_a_rename_a_drop_plus_an_add() {
        let before = crate::App::new("t")
            .projection::<DocA>(Lifecycle::Background)
            .catalog();
        let way1 = crate::App::new("t")
            .projection::<DocB>(Lifecycle::Background)
            .catalog();
        let off = projection_changes(&before, &way1, false);
        assert!(
            off[0].message.contains("Way 1 is off") && off[0].message.contains("will not start"),
            "{}",
            off[0].message
        );
        let on = projection_changes(&before, &way1, true);
        assert!(
            on[0].message.contains("Way 1 will change the table"),
            "{}",
            on[0].message
        );

        let way2 = crate::App::new("t")
            .projection::<DocC>(Lifecycle::Background)
            .catalog();
        let bumped = projection_changes(&before, &way2, false);
        assert!(
            bumped[0].message.contains("way 2") && bumped[0].message.contains("version 1 -> 2"),
            "{}",
            bumped[0].message
        );

        let named = crate::App::new("t")
            .projection::<Named>(Lifecycle::Background)
            .catalog();
        let renamed = crate::App::new("t")
            .projection::<Renamed>(Lifecycle::Background)
            .catalog();
        let rename = projection_changes(&named, &renamed, false);
        assert!(
            rename[0]
                .message
                .contains("a renamed field is a drop plus an add"),
            "{}",
            rename[0].message
        );
    }
}
