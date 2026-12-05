//! A projection block: a typed fold over events, registered as the existing [`crate::Projection`].

use std::any::TypeId;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::event::Event;
use crate::projection::{Lifecycle, ProjectionScenario, ProjectionStorage, RecordedEvent};

/// Row type of a projection block.
pub trait Row:
    Clone
    + PartialEq
    + Default
    + Serialize
    + DeserializeOwned
    + schemars::JsonSchema
    + Send
    + Sync
    + 'static
{
}

impl<T> Row for T where
    T: Clone
        + PartialEq
        + Default
        + Serialize
        + DeserializeOwned
        + schemars::JsonSchema
        + Send
        + Sync
        + 'static
{
}

struct Handler<R> {
    aggregate: &'static str,
    event: &'static str,
    #[allow(clippy::type_complexity)]
    apply: Arc<dyn Fn(&mut R, &Value) -> Result<(), String> + Send + Sync>,
}

struct Given {
    aggregate: String,
    stream_id: String,
    payload: Value,
}

struct Expected<R> {
    key: String,
    row: Option<R>,
}

struct Behavior<R> {
    name: String,
    source: Option<&'static std::panic::Location<'static>>,
    given: Vec<Given>,
    expected: Vec<Expected<R>>,
    expect_error: bool,
}

/// A projection being described.
pub struct Projection<R: Row> {
    name: &'static str,
    doc: &'static str,
    lifecycle: Lifecycle,
    storage: ProjectionStorage,
    version: u32,
    handlers: Vec<Handler<R>>,
    behaviors: Vec<Behavior<R>>,
}

impl<R: Row> Clone for Projection<R> {
    fn clone(&self) -> Self {
        Self {
            name: self.name,
            doc: self.doc,
            lifecycle: self.lifecycle,
            storage: self.storage,
            version: self.version,
            handlers: self
                .handlers
                .iter()
                .map(|handler| Handler {
                    aggregate: handler.aggregate,
                    event: handler.event,
                    apply: Arc::clone(&handler.apply),
                })
                .collect(),
            behaviors: self
                .behaviors
                .iter()
                .map(|behavior| Behavior {
                    name: behavior.name.clone(),
                    source: behavior.source,
                    given: behavior
                        .given
                        .iter()
                        .map(|given| Given {
                            aggregate: given.aggregate.clone(),
                            stream_id: given.stream_id.clone(),
                            payload: given.payload.clone(),
                        })
                        .collect(),
                    expected: behavior
                        .expected
                        .iter()
                        .map(|expected| Expected {
                            key: expected.key.clone(),
                            row: expected.row.clone(),
                        })
                        .collect(),
                    expect_error: behavior.expect_error,
                })
                .collect(),
        }
    }
}

/// Starts a projection named `name` (the catalog name, for example `AccountBalance`).
pub fn projection<R: Row>(name: &'static str) -> Projection<R> {
    Projection {
        name,
        doc: "",
        lifecycle: Lifecycle::Background,
        storage: ProjectionStorage::Document,
        version: 1,
        handlers: Vec::new(),
        behaviors: Vec::new(),
    }
}

impl<R: Row> Projection<R> {
    /// Catalog explanation.
    #[must_use]
    pub fn doc(mut self, doc: &'static str) -> Self {
        self.doc = doc;
        self
    }

    /// How the runner keeps the rows up to date. `Inline` is still refused at registration.
    #[must_use]
    pub fn lifecycle(mut self, lifecycle: Lifecycle) -> Self {
        self.lifecycle = lifecycle;
        self
    }

    /// Stores rows in a table triad creates from the row type, instead of the shared JSON table.
    #[must_use]
    pub fn table(mut self, name: &'static str) -> Self {
        self.storage = ProjectionStorage::Table { name };
        self
    }

    /// Schema version of the row. Must match `Projection::VERSION` on the row type.
    #[must_use]
    pub fn version(mut self, version: u32) -> Self {
        self.version = version;
        self
    }

    /// Folds one event into the row. `reads` is `Aggregate.Event`, taken from [`Event`].
    #[must_use]
    pub fn on<E, F>(mut self, fold: F) -> Self
    where
        E: Event,
        F: Fn(&mut R, &E) + Send + Sync + 'static,
    {
        self.handlers.push(Handler {
            aggregate: E::AGGREGATE,
            event: E::NAME,
            apply: Arc::new(move |row, payload| {
                let event: E =
                    serde_json::from_value(payload.clone()).map_err(|error| error.to_string())?;
                fold(row, &event);
                Ok(())
            }),
        });
        self
    }

    /// Scenarios: given events, then the row. At least one, or `check` fails.
    #[must_use]
    pub fn behaviors<F>(mut self, build: F) -> Self
    where
        F: Fn(&dyn Fn(&str) -> ProjectionDraft<R>) -> Vec<ProjectionBehavior<R>>,
    {
        let start = |name: &str| ProjectionDraft::new(name);
        self.behaviors = build(&start).into_iter().map(Behavior::from).collect();
        self
    }

    /// Lifecycle chosen on the block.
    #[must_use]
    pub fn lifecycle_value(&self) -> Lifecycle {
        self.lifecycle
    }

    /// Catalog name.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Explanation.
    #[must_use]
    pub fn doc_text(&self) -> &'static str {
        self.doc
    }

    /// Row schema version. Must match `Projection::VERSION`.
    #[must_use]
    pub fn version_value(&self) -> u32 {
        self.version
    }

    /// Where the rows are stored.
    #[must_use]
    pub fn storage_value(&self) -> ProjectionStorage {
        self.storage
    }

    /// `Aggregate.Event` labels. Leaks once; [`crate::bind_projection`] caches the slice.
    #[must_use]
    pub fn leak_reads(&self) -> &'static [&'static str] {
        let labels: Vec<&'static str> = self
            .handlers
            .iter()
            .map(|handler| {
                let label = format!("{}.{}", handler.aggregate, handler.event);
                &*Box::leak(label.into_boxed_str())
            })
            .collect();
        Box::leak(labels.into_boxed_slice())
    }

    /// Row key. Events of a folded aggregate use the stream id.
    #[must_use]
    pub fn key(&self, record: &RecordedEvent) -> Option<String> {
        self.handlers
            .iter()
            .any(|handler| handler.aggregate == record.aggregate)
            .then(|| record.stream_id.clone())
    }

    /// Folds one recorded event.
    ///
    /// # Errors
    ///
    /// The payload is not the event type, or the fold returns an error.
    pub fn apply_typed(&self, row: Option<R>, record: &RecordedEvent) -> Result<Option<R>, String> {
        let Some(handler) = self.handlers.iter().find(|handler| {
            handler.aggregate == record.aggregate && handler.event == record.event_type
        }) else {
            return Ok(row);
        };
        let mut row = row.unwrap_or_default();
        let payload = record
            .payload
            .get(&record.event_type)
            .cloned()
            .unwrap_or_else(|| record.payload.clone());
        (handler.apply)(&mut row, &payload)?;
        Ok(Some(row))
    }

    /// Scenarios in the form the gate already runs.
    #[must_use]
    pub fn scenario_list(&self) -> Vec<ProjectionScenario<R>>
    where
        R: crate::Projection,
    {
        self.behaviors
            .iter()
            .map(|behavior| {
                let mut scenario = ProjectionScenario::new(behavior.name.clone());
                if let Some(source) = behavior.source {
                    scenario = scenario.at(source);
                }
                for given in &behavior.given {
                    scenario = scenario.given(
                        given.aggregate.clone(),
                        given.stream_id.clone(),
                        given.payload.clone(),
                    );
                }
                for expected in &behavior.expected {
                    match &expected.row {
                        Some(row) => {
                            scenario = scenario.then_row(expected.key.clone(), row.clone())
                        }
                        None => scenario = scenario.then_absent(expected.key.clone()),
                    }
                }
                if behavior.expect_error {
                    scenario = scenario.then_error();
                }
                scenario
            })
            .collect()
    }
}

/// A projection scenario before its expectations.
pub struct ProjectionDraft<R> {
    name: String,
    source: Option<&'static std::panic::Location<'static>>,
    given: Vec<Given>,
    _row: std::marker::PhantomData<R>,
}

/// A projection scenario collecting `then_row` expectations.
pub struct ProjectionBehavior<R> {
    name: String,
    source: Option<&'static std::panic::Location<'static>>,
    given: Vec<Given>,
    expected: Vec<Expected<R>>,
    expect_error: bool,
}

impl<R> ProjectionDraft<R> {
    fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            source: None,
            given: Vec::new(),
            _row: std::marker::PhantomData,
        }
    }

    /// One past event on `stream`, for aggregate `A`. The first call records the scenario's
    /// `file:line`.
    #[must_use]
    #[track_caller]
    pub fn given<A>(mut self, stream: impl Into<String>, event: impl Serialize) -> Self
    where
        A: super::Aggregate,
    {
        self.source.get_or_insert(std::panic::Location::caller());
        let payload = serde_json::to_value(&event).unwrap_or(Value::Null);
        self.given.push(Given {
            aggregate: A::NAME.to_owned(),
            stream_id: stream.into(),
            payload,
        });
        self
    }

    /// The row at `key` after the events.
    #[must_use]
    #[track_caller]
    pub fn then_row(self, key: impl Into<String>, row: R) -> ProjectionBehavior<R> {
        ProjectionBehavior {
            name: self.name,
            source: Some(self.source.unwrap_or(std::panic::Location::caller())),
            given: self.given,
            expected: vec![Expected {
                key: key.into(),
                row: Some(row),
            }],
            expect_error: false,
        }
    }
}

impl<R> ProjectionBehavior<R> {
    /// Another row expectation.
    #[must_use]
    pub fn and_row(mut self, key: impl Into<String>, row: R) -> Self {
        self.expected.push(Expected {
            key: key.into(),
            row: Some(row),
        });
        self
    }

    /// `key` has no row.
    #[must_use]
    pub fn then_absent(mut self, key: impl Into<String>) -> Self {
        self.expected.push(Expected {
            key: key.into(),
            row: None,
        });
        self
    }
}

impl<R> From<ProjectionBehavior<R>> for Behavior<R> {
    fn from(behavior: ProjectionBehavior<R>) -> Self {
        Self {
            name: behavior.name,
            source: behavior.source,
            given: behavior.given,
            expected: behavior.expected,
            expect_error: behavior.expect_error,
        }
    }
}

static PROJECTIONS: std::sync::LazyLock<
    Mutex<HashMap<TypeId, Box<dyn std::any::Any + Send + Sync>>>,
> = std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

/// Remembers `block` so the row's [`crate::Projection`] impl can fold with it.
pub fn install<R: Row>(block: Projection<R>) {
    PROJECTIONS
        .lock()
        .expect("projection registry")
        .insert(TypeId::of::<R>(), Box::new(block));
}

/// The installed block for `R`.
///
/// # Panics
///
/// `R` was not passed to [`install`], which [`crate::App::projection_block`] does.
pub fn installed<R: Row>() -> Projection<R> {
    PROJECTIONS
        .lock()
        .expect("projection registry")
        .get(&TypeId::of::<R>())
        .and_then(|value| value.downcast_ref::<Projection<R>>())
        .unwrap_or_else(|| {
            panic!(
                "projection `{}` is not installed; register it with App::projection_block",
                std::any::type_name::<R>()
            )
        })
        .clone()
}
