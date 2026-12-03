//! Executing commands: load, decide, check against the declaration, persist.

use std::sync::Arc;

use triad_core::catalog::{AggregateModel, Catalog};
use triad_core::naming::variant_name;
use triad_core::{Aggregate, App, Ctx, DomainError, Persistence};

use crate::store::{NewEvent, Store, StoreError};

/// The result of a successful command.
#[derive(Debug)]
pub struct Executed<A: Aggregate> {
    /// Aggregate version after the command.
    pub version: u64,
    /// Events produced by `decide` (empty when the command was a no-op).
    pub events: Vec<A::Event>,
    /// State after applying the events.
    pub state: A,
}

/// An aggregate loaded from the store.
#[derive(Debug)]
pub struct Loaded<A: Aggregate> {
    /// Current version (0 = never written).
    pub version: u64,
    /// Current state (`A::initial()` when never written).
    pub state: A,
}

/// Why a command did not run. Everything except [`ExecError::Domain`] has a reserved
/// `triad.*` code; domain errors carry the aggregate's own code.
#[derive(Debug, thiserror::Error)]
pub enum ExecError<E: DomainError> {
    /// `decide` rejected the command.
    #[error("{0}")]
    Domain(E),
    /// The aggregate is not registered in the `App` the runtime was built from.
    #[error("aggregate `{0}` is not registered")]
    Unregistered(&'static str),
    /// The aggregate changed between load and save; reload and retry.
    #[error("version conflict, retry the command")]
    Conflict,
    /// `decide` produced an event or error that the command does not declare. Nothing was saved.
    #[error("undeclared behaviour: {0}")]
    UndeclaredBehaviour(String),
    /// Applying the command's events would break an invariant. Nothing was saved.
    #[error("invariant `{0}` would be violated")]
    InvariantViolated(&'static str),
    /// Stored data could not be read back, or replay broke an invariant.
    #[error("corrupt aggregate data: {0}")]
    Corrupt(String),
    /// The store failed.
    #[error("{0}")]
    Store(StoreError),
}

impl<E: DomainError> ExecError<E> {
    /// Stable machine-readable code (`account.insufficient_funds`, `triad.conflict`, …).
    pub fn code(&self) -> &'static str {
        match self {
            Self::Domain(e) => e.code(),
            Self::Unregistered(_) => "triad.unregistered",
            Self::Conflict => "triad.conflict",
            Self::UndeclaredBehaviour(_) => "triad.undeclared_behaviour",
            Self::InvariantViolated(_) => "triad.invariant_violated",
            Self::Corrupt(_) => "triad.corrupt",
            Self::Store(_) => "triad.store_unavailable",
        }
    }
}

impl<E: DomainError> From<StoreError> for ExecError<E> {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Conflict { .. } => Self::Conflict,
            other => Self::Store(other),
        }
    }
}

/// Executes commands for the aggregates of one [`App`] against a [`Store`].
pub struct Runtime<S> {
    store: S,
    catalog: Arc<Catalog>,
}

impl<S: Store> Runtime<S> {
    /// Builds the runtime from the registry. The catalog is computed once here.
    pub fn new(app: &App, store: S) -> Self {
        Self {
            store,
            catalog: Arc::new(app.catalog()),
        }
    }

    /// The catalog of the registered application.
    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    /// The underlying store (for outbox relays and health checks).
    pub fn store(&self) -> &S {
        &self.store
    }

    fn model<A: Aggregate>(&self) -> Result<&AggregateModel, ExecError<A::Error>> {
        self.catalog
            .aggregate(A::NAME)
            .ok_or(ExecError::Unregistered(A::NAME))
    }

    /// Loads the current state and version of one aggregate instance.
    ///
    /// # Errors
    /// [`ExecError::Unregistered`], [`ExecError::Corrupt`] or a store error.
    pub async fn load<A: Aggregate>(&self, id: &A::Id) -> Result<Loaded<A>, ExecError<A::Error>> {
        let model = self.model::<A>()?;
        let id = id.to_string();
        match model.persistence {
            Persistence::EventSourced => {
                let stored = self.store.load_events(A::NAME, &id).await?;
                let events = stored
                    .iter()
                    .map(|e| {
                        serde_json::from_value::<A::Event>(e.payload.clone()).map_err(|err| {
                            ExecError::Corrupt(format!(
                                "event v{} ({}): {err}",
                                e.version, e.event_type
                            ))
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let state = A::replay_checked(&events).map_err(|v| {
                    ExecError::Corrupt(format!("replay broke invariant `{}`", v.invariant))
                })?;
                Ok(Loaded {
                    version: stored.len() as u64,
                    state,
                })
            }
            Persistence::StateStored => match self.store.load_state(A::NAME, &id).await? {
                Some((version, value)) => {
                    let state = serde_json::from_value::<A>(value)
                        .map_err(|err| ExecError::Corrupt(format!("state row: {err}")))?;
                    Ok(Loaded { version, state })
                }
                None => Ok(Loaded {
                    version: 0,
                    state: A::initial(),
                }),
            },
        }
    }

    /// Runs one command: load, `decide`, verify the outcome is declared, persist atomically.
    ///
    /// No retry is done on [`ExecError::Conflict`]; the caller decides (HTTP returns 409).
    ///
    /// # Errors
    /// The domain error from `decide`, or a `triad.*` error (see [`ExecError::code`]).
    pub async fn execute<A: Aggregate>(
        &self,
        id: &A::Id,
        command: &A::Command,
        ctx: &Ctx,
    ) -> Result<Executed<A>, ExecError<A::Error>> {
        let model = self.model::<A>()?;
        let command_name = variant_name(command).unwrap_or_default();
        let declared = model
            .commands
            .iter()
            .find(|c| c.name == command_name)
            .ok_or_else(|| {
                ExecError::UndeclaredBehaviour(format!("command `{command_name}` is not declared"))
            })?;
        let loaded = self.load::<A>(id).await?;
        let events = match loaded.state.decide(command, ctx) {
            Ok(events) => events,
            Err(error) => {
                if declared.errors.iter().any(|c| c == error.code()) {
                    return Err(ExecError::Domain(error));
                }
                return Err(ExecError::UndeclaredBehaviour(format!(
                    "`{command_name}` returned error `{}`, which it does not declare",
                    error.code()
                )));
            }
        };
        let mut new_events = Vec::with_capacity(events.len());
        for event in &events {
            let name = variant_name(event).unwrap_or_default();
            if !declared.emits.contains(&name) {
                return Err(ExecError::UndeclaredBehaviour(format!(
                    "`{command_name}` emitted `{name}`, which it does not declare"
                )));
            }
            let payload = serde_json::to_value(event)
                .map_err(|err| ExecError::Corrupt(format!("serialize {name}: {err}")))?;
            new_events.push(NewEvent {
                event_type: name,
                payload,
            });
        }
        let mut state = loaded.state;
        for event in &events {
            state.evolve(event);
        }
        if let Some(inv) = A::invariants().iter().find(|inv| !(inv.holds)(&state)) {
            return Err(ExecError::InvariantViolated(inv.id));
        }
        let id = id.to_string();
        let version = match model.persistence {
            Persistence::EventSourced => {
                if new_events.is_empty() {
                    loaded.version
                } else {
                    self.store
                        .append_events(A::NAME, &id, loaded.version, &new_events)
                        .await?
                }
            }
            // No events means no change: do not create or bump the row (same as event-sourced).
            Persistence::StateStored if new_events.is_empty() => loaded.version,
            Persistence::StateStored => {
                let value = serde_json::to_value(&state)
                    .map_err(|err| ExecError::Corrupt(format!("serialize state: {err}")))?;
                self.store
                    .save_state(A::NAME, &id, loaded.version, &value, &new_events)
                    .await?
            }
        };
        Ok(Executed {
            version,
            events,
            state,
        })
    }
}
