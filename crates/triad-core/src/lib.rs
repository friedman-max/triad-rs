#![doc = include_str!("../README.md")]
//!
//! `triad-core`: the pure, synchronous heart of triad-rs.
//!
//! * [`Aggregate`] — `decide` / `evolve` as plain functions. No async, no I/O.
//! * [`Spec`] — scenarios (given events, when command, then events/error/state).
//! * [`App`] — the explicit registry. One `app()` function is the map of the system.
//! * [`Catalog`] — the machine-readable model produced by executing the registry.
//! * [`check()`] — runs every scenario, enforces declarations and the coverage gate.
//!
//! # Example
//!
//! A complete aggregate with its scenarios, checked by the gate. This is the whole model; the
//! HTTP routes (`triad-http`), persistence (`triad-runtime`, `triad-store-postgres`), the CLI
//! (`triad-cli`) and the OpenAPI document ([`openapi`]) are all derived from it.
//!
//! ```
//! use triad_core::prelude::*;
//!
//! /// A counter that refuses to go above its limit.
//! #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
//! pub struct Counter {
//!     pub value: u32,
//! }
//!
//! /// Commands accepted by [`Counter`].
//! #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema, Variants)]
//! pub enum CounterCommand {
//!     /// Add to the counter.
//!     Add { by: u32 },
//! }
//!
//! /// Events emitted by [`Counter`].
//! #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema, Variants)]
//! pub enum CounterEvent {
//!     /// The counter went up.
//!     Added { by: u32 },
//! }
//!
//! /// Each error's code, HTTP status and hint, declared once.
//! #[derive(Clone, Debug, PartialEq, Serialize, JsonSchema, DomainError)]
//! pub enum CounterError {
//!     #[triad(code = "counter.over_limit", http = 409, hint = "Add at most 100 in total.")]
//!     OverLimit,
//! }
//! # impl std::fmt::Display for CounterError {
//! #     fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("over the limit") }
//! # }
//! # impl std::error::Error for CounterError {}
//!
//! impl Aggregate for Counter {
//!     const NAME: &'static str = "Counter";
//!     type Id = String;
//!     type Command = CounterCommand;
//!     type Event = CounterEvent;
//!     type Error = CounterError;
//!
//!     fn initial() -> Self {
//!         Self::default()
//!     }
//!
//!     // Pure: no IO, no clock (time comes in through `ctx`).
//!     fn decide(&self, command: &CounterCommand, _ctx: &Ctx) -> Result<Vec<CounterEvent>, CounterError> {
//!         match command {
//!             CounterCommand::Add { by } if self.value + by > 100 => Err(CounterError::OverLimit),
//!             CounterCommand::Add { by } => Ok(vec![CounterEvent::Added { by: *by }]),
//!         }
//!     }
//!
//!     // Total: applies one event, never fails.
//!     fn evolve(&mut self, event: &CounterEvent) {
//!         match event {
//!             CounterEvent::Added { by } => self.value = self.value.saturating_add(*by),
//!         }
//!     }
//!
//!     // What each command may emit and which errors it may return. The runtime refuses
//!     // anything else, and the gate fails on anything without a scenario.
//!     fn declaration() -> Declaration {
//!         Declaration::new()
//!             .doc("A counter with a limit.")
//!             .command(
//!                 CommandDecl::new(CounterCommand::ADD)
//!                     .emits([CounterEvent::ADDED])
//!                     .errors([CounterError::OVER_LIMIT]),
//!             )
//!             .command_docs_of::<CounterCommand>()
//!             .events_of::<CounterEvent>()
//!             .errors_of::<CounterError>()
//!     }
//! }
//!
//! impl Spec for Counter {
//!     fn scenarios() -> Vec<Scenario<Self>> {
//!         vec![
//!             Self::scenario("Adding raises the value")
//!                 .when(CounterCommand::Add { by: 5 })
//!                 .then_events([CounterEvent::Added { by: 5 }])
//!                 .then_state("value is 5", |c| c.value == 5),
//!             Self::scenario("Going over the limit is rejected")
//!                 .given([CounterEvent::Added { by: 99 }])
//!                 .when(CounterCommand::Add { by: 2 })
//!                 .then_error(CounterError::OVER_LIMIT),
//!         ]
//!     }
//! }
//!
//! // The registry: one place that lists every aggregate and how it is stored.
//! fn app() -> App {
//!     App::new("counters").aggregate::<Counter>(Persistence::EventSourced)
//! }
//!
//! // Runs every scenario and the strict coverage gate; panics with a readable report otherwise.
//! triad_core::assert_passes(&app());
//!
//! // The same model, as data for tools and agents.
//! let catalog = app().catalog();
//! assert_eq!(catalog.aggregates[0].commands[0].emits, ["Added"]);
//! assert_eq!(catalog.aggregates[0].errors[0].http, Some(409));
//! ```

// Lets the derive macros' `::triad_core::..` paths resolve inside this crate's own tests.
extern crate self as triad_core;

pub mod aggregate;
pub mod app;
pub mod blocks;
pub mod catalog;
pub mod check;
pub mod evolution;
pub mod mermaid;
pub mod naming;
pub mod openapi;
pub mod projection;
pub mod query;
pub mod scenario;
pub mod schema;

pub use aggregate::{
    Aggregate, CommandDecl, Ctx, Declaration, DomainError, ErrorCodes, ErrorDecl, EventDecl,
    Invariant, InvariantViolation, Persistence, Spec, UpcastFn, UpcastStep, Variants,
};
pub use app::{App, StateFold};
pub use catalog::{CATALOG_VERSION, Catalog};
pub use check::{
    CheckOptions, CheckReport, Severity, Violation, ViolationKind, assert_passes,
    assert_passes_with, check,
};
pub use evolution::{
    apply_upcasters, assert_model_snapshot, breaking_event_changes, structural_diff,
};
pub use projection::{
    ColumnChange, ColumnDef, ErasedProjection, GivenEvent, Lifecycle, Projection, ProjectionModel,
    ProjectionScenario, ProjectionStorage, RecordedEvent, fold_projection,
    projection_auto_migrate_enabled, projection_changes, record_given,
};
pub use query::{QueryDecl, QueryError, QueryModel, QueryScenario};
pub use scenario::Scenario;
pub use schema::schema_for;
/// `#[derive(DomainError)]` and `#[derive(Variants)]`; see [`triad_macros`].
#[cfg(feature = "derive")]
pub use triad_macros::{DomainError, Variants};

/// Everything an application's domain crate normally needs.
///
/// `Serialize`, `Deserialize` and `JsonSchema` are the derive macros from `serde` and
/// `schemars`. Those crates have to be direct dependencies of the crate that uses the derives:
/// the macros expand to `::serde` and `::schemars` paths, which Rust resolves in *your* crate,
/// not in `triad-core`. Without them the compiler reports `cannot find crate 'schemars'` /
/// `cannot find crate 'serde'`. The scaffold's `Cargo.toml` already lists them:
///
/// ```toml
/// serde = { version = "1", features = ["derive"] }
/// schemars = "1"
/// ```
pub mod prelude {
    pub use crate::{
        Aggregate, App, CommandDecl, Ctx, Declaration, DomainError, ErrorCodes, ErrorDecl,
        EventDecl, Invariant, Lifecycle, Persistence, Projection, ProjectionScenario, QueryDecl,
        QueryError, QueryScenario, RecordedEvent, Scenario, Spec, Variants,
    };
    pub use schemars::JsonSchema;
    pub use serde::{Deserialize, Serialize};
}
