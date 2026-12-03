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
pub mod evolution;
pub mod naming;
pub mod scenario;
pub mod schema;

pub use aggregate::{
    Aggregate, CommandDecl, Ctx, Declaration, DomainError, ErrorDecl, EventDecl, Invariant,
    InvariantViolation, Persistence, Spec, UpcastFn, UpcastStep,
};
pub use app::App;
pub use catalog::{CATALOG_VERSION, Catalog};
pub use check::{
    CheckOptions, CheckReport, Severity, Violation, ViolationKind, assert_passes,
    assert_passes_with, check,
};
pub use evolution::{
    apply_upcasters, assert_model_snapshot, breaking_event_changes, structural_diff,
};
pub use scenario::Scenario;
pub use schema::schema_for;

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
        Aggregate, App, CommandDecl, Ctx, Declaration, DomainError, ErrorDecl, EventDecl,
        Invariant, Persistence, Scenario, Spec,
    };
    pub use schemars::JsonSchema;
    pub use serde::{Deserialize, Serialize};
}
