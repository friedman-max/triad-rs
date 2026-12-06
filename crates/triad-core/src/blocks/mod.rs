//! Self-contained blocks for aggregates, commands, events, projections, queries and processes.
//!
//! Each block is one declarative definition: docs, route, types, rule and behaviors. The blocks
//! compile into the same [`crate::Declaration`] the catalog, the gate, OpenAPI and the runtime
//! already consume. The legacy [`crate::Aggregate`] trait stays supported.
//!
//! ```ignore
//! command::<Account>("Withdraw")
//!     .post("/accounts/{id}/withdraw")
//!     .summary("Withdraw money")
//!     .input::<Withdraw>()
//!     .emits::<Withdrawn>()
//!     .rejects(AccountError::NotOpen, 409, "The account has not been opened")
//!     .decide(|account, input| { /* one event, or a declared error */ })
//!     .behaviors(|scenario| vec![
//!         scenario("rejected when closed")
//!             .when(Withdraw { amount_cents: cents(1) })
//!             .then_rejected(AccountError::NotOpen)
//!             .and_status(409),
//!     ])
//! ```

mod aggregate;
mod command;
mod event;
mod phrase;
mod process;
mod projection;
mod query;

pub use aggregate::{Aggregate, AggregateBlock, AggregateBuilder, NoEvolve, aggregate, cached};
pub use command::{
    Behavior, BehaviorDraft, Command, CommandBuilder, Many, Missing, One, Set, command,
    command_name,
};
pub use event::{Event, EventBlock, event};
pub use phrase::TABLE as PHRASES;
pub use process::{CommandIntent, Process, ProcessBehavior, ProcessDraft, ReactCtx, process};
pub use projection::{
    Projection, ProjectionBehavior, ProjectionDraft, Row, install as install_projection,
    installed as installed_projection, projection,
};
pub use query::{Problem, Query, QueryBehavior, QueryDraft, query};

pub(crate) use aggregate::response_for;
pub use phrase::check_http;
pub(crate) use phrase::check_outcome;
pub(crate) use phrase::response_status;
pub use process::ProcessModel;

/// Builds the event enum and implements [`Event`](self::Event) for each payload.
///
/// Payloads are the variant names: define `struct Opened` before the macro. The enum is
/// externally tagged, so stored JSON stays `{"Opened": {..}}`.
#[macro_export]
macro_rules! events {
    (
        $(#[$enum_meta:meta])*
        $vis:vis enum $name:ident for $agg:ty {
            $($(#[$var_meta:meta])* $variant:ident),* $(,)?
        }
    ) => {
        $(#[$enum_meta])*
        #[derive(Clone, Debug, PartialEq, ::serde::Serialize, ::serde::Deserialize, ::schemars::JsonSchema, $crate::Variants)]
        $vis enum $name {
            $($(#[$var_meta])* $variant($variant)),*
        }
        $(
            impl ::std::convert::From<$variant> for $name {
                fn from(value: $variant) -> Self {
                    Self::$variant(value)
                }
            }
            impl $crate::blocks::Event for $variant {
                const NAME: &'static str = stringify!($variant);
                const AGGREGATE: &'static str = <$agg as $crate::blocks::Aggregate>::NAME;
            }
        )*
    };
}

/// Builds the command enum as externally tagged newtype variants, one per input struct.
#[macro_export]
macro_rules! commands {
    (
        $(#[$enum_meta:meta])*
        $vis:vis enum $name:ident for $agg:ty {
            $($(#[$var_meta:meta])* $variant:ident),* $(,)?
        }
    ) => {
        $(#[$enum_meta])*
        #[derive(Clone, Debug, PartialEq, ::serde::Serialize, ::serde::Deserialize, ::schemars::JsonSchema, $crate::Variants)]
        $vis enum $name {
            $($(#[$var_meta])* $variant($variant)),*
        }
        const _: () = {
            fn _assert_aggregate() {
                let _ = stringify!($agg);
            }
        };
    };
}

/// Implements the legacy [`Aggregate`](crate::Aggregate) and [`Spec`](crate::Spec) traits by
/// calling `build` once and dispatching each command to its own `decide`.
///
/// `build` is `fn() -> AggregateBlock<State>`. The legacy trait stays so the runtime, HTTP and
/// the web UI keep one code path.
#[macro_export]
macro_rules! bind_aggregate {
    ($state:ty, $command:ty, $build:path) => {
        impl $crate::Aggregate for $state {
            const NAME: &'static str = <$state as $crate::blocks::Aggregate>::NAME;
            type Id = <$state as $crate::blocks::Aggregate>::Id;
            type Command = $command;
            type Event = <$state as $crate::blocks::Aggregate>::Event;
            type Error = <$state as $crate::blocks::Aggregate>::Error;

            fn initial() -> Self {
                <$state as $crate::blocks::Aggregate>::initial()
            }

            fn decide(
                &self,
                command: &Self::Command,
                ctx: &$crate::Ctx,
            ) -> Result<Vec<Self::Event>, Self::Error> {
                $crate::blocks::cached($build).dispatch(self, command, ctx)
            }

            fn evolve(&mut self, event: &Self::Event) {
                $crate::blocks::cached($build).evolve_state(self, event);
            }

            fn declaration() -> $crate::Declaration {
                $crate::blocks::cached($build).to_declaration()
            }

            fn invariants() -> Vec<$crate::Invariant<Self>> {
                $crate::blocks::cached($build).invariants()
            }

            fn state_schema() -> Option<::serde_json::Value> {
                Some($crate::schema_for::<Self>())
            }

            fn registration_notes() -> Vec<String> {
                $crate::blocks::cached($build).registration_notes()
            }
        }

        impl $crate::Spec for $state {
            fn scenarios() -> Vec<$crate::Scenario<Self>> {
                $crate::blocks::cached($build).to_scenarios()
            }
        }
    };
}

/// Implements [`Projection`](crate::Projection) for a row by folding with the installed block.
///
/// Call [`App::projection_block`](crate::App::projection_block) so the block is installed before
/// the runner asks the trait for `reads` or `apply`. `$version` must match [`.version`](crate::blocks::Projection::version).
#[macro_export]
macro_rules! bind_projection {
    ($row:ty, $name:literal, $version:expr) => {
        impl $crate::Projection for $row {
            const NAME: &'static str = $name;
            const VERSION: u32 = $version;

            fn doc() -> &'static str {
                $crate::blocks::installed_projection::<$row>().doc_text()
            }

            fn storage() -> $crate::ProjectionStorage {
                $crate::blocks::installed_projection::<$row>().storage_value()
            }

            fn reads() -> &'static [&'static str] {
                static READS: ::std::sync::OnceLock<&'static [&'static str]> =
                    ::std::sync::OnceLock::new();
                READS.get_or_init(|| $crate::blocks::installed_projection::<$row>().leak_reads())
            }

            fn key(record: &$crate::RecordedEvent) -> Option<String> {
                $crate::blocks::installed_projection::<$row>().key(record)
            }

            fn apply(
                row: Option<Self>,
                record: &$crate::RecordedEvent,
            ) -> Result<Option<Self>, String> {
                $crate::blocks::installed_projection::<$row>().apply_typed(row, record)
            }

            fn scenarios() -> Vec<$crate::ProjectionScenario<Self>> {
                $crate::blocks::installed_projection::<$row>().scenario_list()
            }
        }
    };
}
