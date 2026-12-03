//! Executing commands: load, decide, check against the declaration, persist.

use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::Duration;

use triad_core::catalog::{AggregateModel, Catalog};
use triad_core::naming::variant_name;
use triad_core::{Aggregate, App, Ctx, DomainError, Persistence};

use crate::store::{EnrichedEvent, EventMeta, EventWrite, Store, StoreError};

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
    /// `decide` or `evolve` panicked. Nothing was saved. The message is for the server log;
    /// HTTP responses replace it with a generic detail.
    #[error("internal error: {0}")]
    Panicked(String),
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
            Self::Panicked(_) => "triad.internal",
        }
    }
}

/// How [`Runtime::execute_with`] retries a version conflict caused by a concurrent writer.
///
/// A conflict caused by [`ExecuteOptions::expected_version`] is not retried: the caller asked
/// for a specific version and it was already gone.
#[derive(Clone, Debug)]
pub struct RetryPolicy {
    /// Total attempts, including the first. Values below 1 are treated as 1.
    pub attempts: u32,
    /// Delay before the second attempt.
    pub initial_delay: Duration,
    /// Cap on the exponential backoff.
    pub max_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            attempts: 3,
            initial_delay: Duration::from_millis(5),
            max_delay: Duration::from_millis(40),
        }
    }
}

/// Options for [`Runtime::execute_with`]. The default matches [`Runtime::execute`]: no expected
/// version, no retry.
#[derive(Clone, Debug, Default)]
pub struct ExecuteOptions {
    /// When set, the command runs only if the loaded version is still this value.
    pub expected_version: Option<u64>,
    /// Retries a race ([`ExecError::Conflict`] from the store) with backoff.
    pub retry: Option<RetryPolicy>,
}

impl ExecuteOptions {
    /// Run the command only when the aggregate is still at `version`.
    #[must_use]
    pub fn at_version(version: u64) -> Self {
        Self {
            expected_version: Some(version),
            retry: None,
        }
    }

    /// Retry store conflicts using `policy`.
    #[must_use]
    pub fn retrying(policy: RetryPolicy) -> Self {
        Self {
            expected_version: None,
            retry: Some(policy),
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
                let stored = self.store.load_enriched(A::NAME, &id).await?;
                let events = stored
                    .iter()
                    .map(decode_stored::<A>)
                    .collect::<Result<Vec<_>, _>>()?;
                let state =
                    match std::panic::catch_unwind(AssertUnwindSafe(|| A::replay_checked(&events)))
                    {
                        Ok(Ok(state)) => state,
                        Ok(Err(violation)) => {
                            return Err(ExecError::Corrupt(format!(
                                "replay broke invariant `{}`",
                                violation.invariant
                            )));
                        }
                        Err(payload) => {
                            return Err(ExecError::Panicked(panic_message(payload.as_ref())));
                        }
                    };
                let version = u64::try_from(stored.len()).unwrap_or(u64::MAX);
                Ok(Loaded { version, state })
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
    /// No retry is done on [`ExecError::Conflict`]; the caller decides (HTTP returns 409) or
    /// passes [`ExecuteOptions::retrying`] to [`execute_with`](Self::execute_with).
    ///
    /// # Errors
    /// The domain error from `decide`, or a `triad.*` error (see [`ExecError::code`]). A panic
    /// in `decide` or `evolve` becomes [`ExecError::Panicked`] and nothing is saved.
    pub async fn execute<A: Aggregate>(
        &self,
        id: &A::Id,
        command: &A::Command,
        ctx: &Ctx,
    ) -> Result<Executed<A>, ExecError<A::Error>> {
        self.execute_with(id, command, ctx, ExecuteOptions::default())
            .await
    }

    /// [`execute`](Self::execute) with an expected version and optional conflict retry.
    ///
    /// `expected_version` is checked after the load and before `decide`. A mismatch is
    /// [`ExecError::Conflict`] and is not retried. A conflict from a concurrent writer is
    /// retried only when [`ExecuteOptions::retry`] is set and `expected_version` is `None`.
    ///
    /// # Errors
    /// The same errors as [`execute`](Self::execute). Retry sleeps on a Tokio timer, so this
    /// must run inside a Tokio runtime when a retry policy is set.
    pub async fn execute_with<A: Aggregate>(
        &self,
        id: &A::Id,
        command: &A::Command,
        ctx: &Ctx,
        options: ExecuteOptions,
    ) -> Result<Executed<A>, ExecError<A::Error>> {
        let attempts = options
            .retry
            .as_ref()
            .map(|policy| policy.attempts.max(1))
            .unwrap_or(1);
        let mut delay = options.retry.as_ref().map(|policy| policy.initial_delay);
        let max_delay = options
            .retry
            .as_ref()
            .map(|policy| policy.max_delay)
            .unwrap_or(Duration::ZERO);
        let mut attempt = 0u32;
        loop {
            attempt += 1;
            match self
                .execute_once::<A>(id, command, ctx, options.expected_version)
                .await
            {
                Err(ExecError::Conflict)
                    if options.expected_version.is_none() && attempt < attempts =>
                {
                    if let Some(wait) = delay {
                        tokio::time::sleep(wait).await;
                        let next = wait.saturating_mul(2);
                        delay = Some(if max_delay.is_zero() {
                            next
                        } else {
                            next.min(max_delay)
                        });
                    }
                }
                other => return other,
            }
        }
    }

    async fn execute_once<A: Aggregate>(
        &self,
        id: &A::Id,
        command: &A::Command,
        ctx: &Ctx,
        expected_version: Option<u64>,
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
        if expected_version.is_some_and(|expected| expected != loaded.version) {
            return Err(ExecError::Conflict);
        }
        let mut ctx = ctx.clone();
        if ctx.aggregate_id.is_none() {
            ctx.aggregate_id = Some(id.to_string());
        }
        let events =
            match std::panic::catch_unwind(AssertUnwindSafe(|| loaded.state.decide(command, &ctx)))
            {
                Ok(Ok(events)) => events,
                Ok(Err(error)) => {
                    if declared.errors.iter().any(|c| c == error.code()) {
                        return Err(ExecError::Domain(error));
                    }
                    return Err(ExecError::UndeclaredBehaviour(format!(
                        "`{command_name}` returned error `{}`, which it does not declare",
                        error.code()
                    )));
                }
                Err(payload) => return Err(ExecError::Panicked(panic_message(payload.as_ref()))),
            };
        let declaration = A::declaration();
        let meta = event_meta(&ctx);
        let mut writes = Vec::with_capacity(events.len());
        for event in &events {
            let name = variant_name(event).unwrap_or_default();
            if !declared.emits.contains(&name) {
                return Err(ExecError::UndeclaredBehaviour(format!(
                    "`{command_name}` emitted `{name}`, which it does not declare"
                )));
            }
            let payload = serde_json::to_value(event)
                .map_err(|err| ExecError::Corrupt(format!("serialize {name}: {err}")))?;
            let schema_version = declaration
                .events
                .iter()
                .find(|candidate| candidate.name == name)
                .map(|candidate| candidate.version)
                .unwrap_or(1);
            writes.push(EventWrite {
                event_type: name,
                payload,
                schema_version,
                meta: meta.clone(),
            });
        }
        let mut state = loaded.state;
        for event in &events {
            if let Err(payload) = std::panic::catch_unwind(AssertUnwindSafe(|| {
                state.evolve(event);
            })) {
                return Err(ExecError::Panicked(panic_message(payload.as_ref())));
            }
        }
        let broken = std::panic::catch_unwind(AssertUnwindSafe(|| {
            A::invariants()
                .into_iter()
                .find(|inv| !(inv.holds)(&state))
                .map(|inv| inv.id)
        }));
        match broken {
            Ok(Some(id)) => return Err(ExecError::InvariantViolated(id)),
            Ok(None) => {}
            Err(payload) => return Err(ExecError::Panicked(panic_message(payload.as_ref()))),
        }
        let id = id.to_string();
        let version = match model.persistence {
            Persistence::EventSourced => {
                if writes.is_empty() {
                    loaded.version
                } else {
                    self.store
                        .append_writes(A::NAME, &id, loaded.version, &writes)
                        .await?
                }
            }
            // No events means no change: do not create or bump the row (same as event-sourced).
            Persistence::StateStored if writes.is_empty() => loaded.version,
            Persistence::StateStored => {
                let value = serde_json::to_value(&state)
                    .map_err(|err| ExecError::Corrupt(format!("serialize state: {err}")))?;
                self.store
                    .save_state_writes(A::NAME, &id, loaded.version, &value, &writes)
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

fn event_meta(ctx: &Ctx) -> EventMeta {
    EventMeta {
        actor: ctx.actor.clone(),
        tenant: ctx.tenant.clone(),
        correlation_id: ctx.correlation_id.clone(),
        causation_id: ctx.causation_id.clone(),
    }
}

fn decode_stored<A: Aggregate>(stored: &EnrichedEvent) -> Result<A::Event, ExecError<A::Error>> {
    let declaration = A::declaration();
    let current = declaration
        .events
        .iter()
        .find(|event| event.name == stored.event_type);
    let needs_upcast = match current {
        Some(event) => stored.schema_version != event.version,
        None => true,
    };
    let payload = if needs_upcast {
        match triad_core::apply_upcasters(
            &declaration,
            &stored.event_type,
            stored.schema_version,
            stored.payload.clone(),
        ) {
            Ok(payload) => payload,
            Err(upcast_error) => {
                if current.is_some() {
                    if let Ok(event) = serde_json::from_value::<A::Event>(stored.payload.clone()) {
                        return Ok(event);
                    }
                }
                return Err(ExecError::Corrupt(format!(
                    "event stream v{} ({}): {upcast_error}. Add #[serde(default)], or EventDecl::version with upcast_from",
                    stored.version, stored.event_type
                )));
            }
        }
    } else {
        stored.payload.clone()
    };
    serde_json::from_value(payload).map_err(|err| {
        ExecError::Corrupt(format!(
            "event stream v{} ({}): {err}",
            stored.version, stored.event_type
        ))
    })
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "unknown panic payload".to_owned()
    }
}
