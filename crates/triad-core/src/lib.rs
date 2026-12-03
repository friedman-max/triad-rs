//! `triad-core`: the pure, synchronous heart of triad-rs.
//!
//! * [`Aggregate`] — `decide` / `evolve` as plain functions. No async, no I/O.
//! * [`Spec`] — scenarios (given events, when command, then events/error/state).
//! * [`App`] — the explicit registry. One `app()` function is the map of the system.
//! * [`Catalog`] — the machine-readable model produced by executing the registry.
//! * [`check`] — runs every scenario, enforces declarations and the coverage gate.

pub mod aggregate;
pub mod app;
pub mod catalog;
pub mod check;
pub mod naming;
pub mod scenario;
pub mod schema;

pub use aggregate::{
    Aggregate, CommandDecl, Ctx, Declaration, DomainError, ErrorDecl, EventDecl, Invariant,
    InvariantViolation, Persistence, Spec,
};
pub use app::App;
pub use catalog::{CATALOG_VERSION, Catalog};
pub use check::{
    CheckOptions, CheckReport, Severity, Violation, ViolationKind, assert_passes,
    assert_passes_with, check,
};
pub use scenario::Scenario;
pub use schema::schema_for;

/// Everything an application's domain crate normally needs.
pub mod prelude {
    pub use crate::{
        Aggregate, App, CommandDecl, Ctx, Declaration, DomainError, ErrorDecl, EventDecl,
        Invariant, Persistence, Scenario, Spec,
    };
    pub use schemars::JsonSchema;
    pub use serde::{Deserialize, Serialize};
}
