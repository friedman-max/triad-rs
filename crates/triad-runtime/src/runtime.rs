//! Executing commands: load, decide, check against the declaration, persist.

use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::Duration;

use triad_core::catalog::{AggregateModel, Catalog};
use triad_core::naming::variant_name;
use triad_core::{
    Aggregate, App, Ctx, Declaration, DomainError, ErasedProjection, Persistence, QueryDecl,
};

use tracing::Instrument;

use crate::cache::StateCache;

use crate::store::{
    ApplyOutcome, CachedCommand, EnrichedEvent, EventMeta, EventWrite, IdempotencyWrite, Store,
    StoreError,
};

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
    /// An idempotency key was reused with a different command. Nothing new was saved.
    #[error("idempotency key was already used for a different command")]
    IdempotencyMismatch,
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
            Self::IdempotencyMismatch => "triad.idempotency_mismatch",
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
    /// When set, a repeated command with this key returns the stored result and does not
    /// append again. A different command with the same key is [`ExecError::IdempotencyMismatch`].
    pub idempotency_key: Option<String>,
}

impl ExecuteOptions {
    /// Run the command only when the aggregate is still at `version`.
    #[must_use]
    pub fn at_version(version: u64) -> Self {
        Self {
            expected_version: Some(version),
            retry: None,
            idempotency_key: None,
        }
    }

    /// Retry store conflicts using `policy`.
    #[must_use]
    pub fn retrying(policy: RetryPolicy) -> Self {
        Self {
            expected_version: None,
            retry: Some(policy),
            idempotency_key: None,
        }
    }

    /// Cache the result of this command under `key`.
    #[must_use]
    pub fn idempotent(key: impl Into<String>) -> Self {
        Self {
            expected_version: None,
            retry: None,
            idempotency_key: Some(key.into()),
        }
    }
}

impl<E: DomainError> From<StoreError> for ExecError<E> {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Conflict { .. } => Self::Conflict,
            StoreError::IdempotencyMismatch => Self::IdempotencyMismatch,
            other => Self::Store(other),
        }
    }
}

/// Executes commands for the aggregates of one [`App`] against a [`Store`].
pub struct Runtime<S> {
    store: S,
    catalog: Arc<Catalog>,
    /// Each aggregate's declaration, built once (versions and upcasters for every stored event).
    declarations: HashMap<&'static str, Declaration>,
    projections: Vec<ErasedProjection>,
    queries: Vec<QueryDecl>,
    cache: Option<StateCache>,
}

impl<S: Store> Runtime<S> {
    /// Builds the runtime from the registry. The catalog and every declaration are computed
    /// once here, not per command.
    pub fn new(app: &App, store: S) -> Self {
        Self {
            store,
            catalog: Arc::new(app.catalog()),
            declarations: app.declarations().into_iter().collect(),
            projections: app.projections().to_vec(),
            queries: app.queries(),
            cache: None,
        }
    }

    /// Keeps up to `capacity` event-sourced states in memory, so a command reads only the events
    /// appended since the state was cached instead of replaying the whole stream.
    ///
    /// Safe with several processes on one store: a cached state is a prefix of an append-only
    /// stream, the load always reads the newer events from the store, and optimistic
    /// concurrency still rejects a stale write. Do not enable it if something outside the
    /// runtime deletes or rewrites stored events while the process runs (for example a test
    /// that truncates tables between cases). State-stored aggregates are not cached: their load
    /// is already one row.
    #[must_use]
    pub fn with_state_cache(mut self, capacity: usize) -> Self {
        self.cache = (capacity > 0).then(|| StateCache::new(capacity));
        self
    }

    /// The catalog of the registered application.
    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    /// Declared queries, in registration order.
    pub fn queries(&self) -> &[QueryDecl] {
        &self.queries
    }

    /// The underlying store (for outbox relays and health checks).
    pub fn store(&self) -> &S {
        &self.store
    }

    /// Runs a declared query. On-request projections are folded from the log; the others are
    /// read at the version currently serving reads.
    ///
    /// # Errors
    /// Unknown query, not found, or a store failure.
    pub async fn query(
        &self,
        name: &str,
        params: &serde_json::Value,
    ) -> Result<serde_json::Value, crate::QueryExecError> {
        let declarations = self
            .declarations
            .iter()
            .map(|(aggregate, declaration)| ((*aggregate).to_owned(), declaration.clone()))
            .collect();
        crate::projection::execute_query(
            &self.store,
            &self.projections,
            &self.queries,
            &declarations,
            name,
            params,
        )
        .await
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
            Persistence::EventSourced => self.load_event_sourced::<A>(&id).await,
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

    fn declaration<A: Aggregate>(&self) -> Result<&Declaration, ExecError<A::Error>> {
        self.declarations
            .get(A::NAME)
            .ok_or(ExecError::Unregistered(A::NAME))
    }

    async fn load_event_sourced<A: Aggregate>(
        &self,
        id: &str,
    ) -> Result<Loaded<A>, ExecError<A::Error>> {
        let declaration = self.declaration::<A>()?;
        let cached = self
            .cache
            .as_ref()
            .and_then(|cache| cache.get::<A>(A::NAME, id));
        let (from_version, mut state) = match cached {
            Some((version, state)) => (version, Some(state)),
            None => (0, None),
        };
        let stored = if from_version == 0 {
            self.store.load_enriched(A::NAME, id).await?
        } else {
            self.store
                .load_enriched_after(A::NAME, id, from_version)
                .await?
        };
        // A gap between the cached version and the first new event means the cache does not
        // describe this stream (it was rewritten under us): drop it and replay from the start.
        if state.is_some()
            && stored
                .first()
                .is_some_and(|e| e.version != from_version + 1)
        {
            if let Some(cache) = &self.cache {
                cache.forget(A::NAME, id);
            }
            return Box::pin(self.load_event_sourced::<A>(id)).await;
        }
        let version = from_version + u64::try_from(stored.len()).unwrap_or(u64::MAX);
        let events = stored
            .into_iter()
            .map(|event| decode_stored::<A>(declaration, event))
            .collect::<Result<Vec<_>, _>>()?;
        let folded = std::panic::catch_unwind(AssertUnwindSafe(|| match state.take() {
            None => A::replay_checked(&events),
            Some(mut state) => {
                let invariants = A::invariants();
                for (index, event) in events.iter().enumerate() {
                    state.evolve(event);
                    if let Some(broken) = invariants.iter().find(|inv| !(inv.holds)(&state)) {
                        return Err(triad_core::InvariantViolation {
                            invariant: broken.id,
                            after_event: Some(index),
                        });
                    }
                }
                Ok(state)
            }
        }));
        let state = match folded {
            Ok(Ok(state)) => state,
            Ok(Err(violation)) => {
                return Err(ExecError::Corrupt(format!(
                    "replay broke invariant `{}`",
                    violation.invariant
                )));
            }
            Err(payload) => return Err(ExecError::Panicked(panic_message(payload.as_ref()))),
        };
        if let Some(cache) = &self.cache {
            cache.put(A::NAME, id, version, state.clone());
        }
        Ok(Loaded { version, state })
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
    /// Every call runs inside a `triad.command` [`tracing`] span with the fields `aggregate`,
    /// `id`, `command`, `correlation_id`, and, when it finishes, `version`, `events`,
    /// `outcome` (`ok` or the error code) and `elapsed_us`. Failures other than domain errors
    /// are also logged at `warn`. Install any `tracing` subscriber to see them; an
    /// OpenTelemetry layer (`tracing-opentelemetry`) turns the spans into traces.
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
        // One serialization for the span and the declaration lookup. `execute_once` used to
        // call `variant_name` again.
        let command_name = variant_name(command).unwrap_or_default();
        let span = tracing::info_span!(
            "triad.command",
            aggregate = A::NAME,
            id = %id,
            command = %command_name,
            correlation_id = ctx.correlation_id.as_deref(),
            version = tracing::field::Empty,
            events = tracing::field::Empty,
            outcome = tracing::field::Empty,
            elapsed_us = tracing::field::Empty,
        );
        let started = std::time::Instant::now();
        let result = self
            .execute_attempts::<A>(id, command, ctx, options, &command_name)
            .instrument(span.clone())
            .await;
        let elapsed = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        span.record("elapsed_us", elapsed);
        match &result {
            Ok(done) => {
                span.record("version", done.version);
                span.record("events", done.events.len());
                span.record("outcome", "ok");
            }
            Err(error) => {
                span.record("outcome", error.code());
                // Domain rejections are normal; anything else deserves a warning in the log.
                if !matches!(error, ExecError::Domain(_)) {
                    span.in_scope(|| tracing::warn!(code = error.code(), %error, "command failed"));
                }
            }
        }
        result
    }

    async fn execute_attempts<A: Aggregate>(
        &self,
        id: &A::Id,
        command: &A::Command,
        ctx: &Ctx,
        options: ExecuteOptions,
        command_name: &str,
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
                .execute_once::<A>(
                    id,
                    command,
                    ctx,
                    options.expected_version,
                    options.idempotency_key.as_deref(),
                    command_name,
                )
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
        idempotency_key: Option<&str>,
        command_name: &str,
    ) -> Result<Executed<A>, ExecError<A::Error>> {
        let model = self.model::<A>()?;
        // The fingerprint is only needed to detect a reused idempotency key.
        let fingerprint = match idempotency_key {
            Some(_) => serde_json::to_string(command)
                .map_err(|err| ExecError::Corrupt(format!("fingerprint {command_name}: {err}")))?,
            None => String::new(),
        };
        let stream_id = id.to_string();
        if let Some(key) = idempotency_key {
            if let Some(cached) = self
                .store
                .lookup_idempotency(A::NAME, &stream_id, key)
                .await?
            {
                return replay_cached::<A>(cached, &fingerprint);
            }
        }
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
                    // The other writer can commit this same key between the lookup above
                    // and this load. Without a second look, `decide` sees the new state
                    // and returns a domain error instead of the stored result.
                    if let Some(key) = idempotency_key {
                        if let Some(cached) = self
                            .store
                            .lookup_idempotency(A::NAME, &stream_id, key)
                            .await?
                        {
                            return replay_cached::<A>(cached, &fingerprint);
                        }
                    }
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
        let declaration = self.declaration::<A>()?;
        let meta = event_meta(&ctx);
        let mut writes = Vec::with_capacity(events.len());
        for event in &events {
            // Serialize once: the externally tagged JSON carries the variant name as its key.
            let payload = serde_json::to_value(event)
                .map_err(|err| ExecError::Corrupt(format!("serialize event: {err}")))?;
            let name = tag_of(&payload).unwrap_or_default();
            if !declared.emits.contains(&name) {
                return Err(ExecError::UndeclaredBehaviour(format!(
                    "`{command_name}` emitted `{name}`, which it does not declare"
                )));
            }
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
        let to_json = |value: Result<serde_json::Value, serde_json::Error>, what: &str| {
            value.map_err(|err| ExecError::Corrupt(format!("serialize {what}: {err}")))
        };
        // The state is serialized once, and only when something stores it.
        let state_json = match (model.persistence, idempotency_key) {
            (Persistence::StateStored, _) | (_, Some(_)) => {
                Some(to_json(serde_json::to_value(&state), "state")?)
            }
            (Persistence::EventSourced, None) => None,
        };
        let idempotency = idempotency_key.map(|key| IdempotencyWrite {
            key: key.to_owned(),
            fingerprint: fingerprint.clone(),
            events: serde_json::Value::Array(writes.iter().map(|w| w.payload.clone()).collect()),
            state: state_json.clone().unwrap_or_default(),
        });
        let version = match (model.persistence, writes.is_empty(), idempotency) {
            (_, true, Some(write)) => {
                let cached = CachedCommand {
                    key: write.key.clone(),
                    fingerprint: write.fingerprint.clone(),
                    version: loaded.version,
                    events: write.events.clone(),
                    state: write.state.clone(),
                };
                return match self
                    .store
                    .remember_idempotency(A::NAME, &stream_id, &cached)
                    .await?
                {
                    ApplyOutcome::Applied { version } => Ok(Executed {
                        version,
                        events,
                        state,
                    }),
                    ApplyOutcome::Replayed(stored) => replay_cached(stored, &fingerprint),
                };
            }
            (Persistence::EventSourced, true, None) => loaded.version,
            (Persistence::EventSourced, false, None) => {
                let version = self
                    .store
                    .append_writes(A::NAME, &stream_id, loaded.version, &writes)
                    .await?;
                if let Some(cache) = &self.cache {
                    cache.put(A::NAME, &stream_id, version, state.clone());
                }
                version
            }
            (Persistence::EventSourced, false, Some(write)) => {
                let outcome = self
                    .store
                    .append_idempotent(A::NAME, &stream_id, loaded.version, &writes, &write)
                    .await?;
                return applied_or_replayed(outcome, &fingerprint, events, state);
            }
            (Persistence::StateStored, true, None) => loaded.version,
            (Persistence::StateStored, false, None) => {
                let value = state_json.unwrap_or_default();
                self.store
                    .save_state_writes(A::NAME, &stream_id, loaded.version, &value, &writes)
                    .await?
            }
            (Persistence::StateStored, false, Some(write)) => {
                let value = state_json.unwrap_or_default();
                let outcome = self
                    .store
                    .save_state_idempotent(
                        A::NAME,
                        &stream_id,
                        loaded.version,
                        &value,
                        &writes,
                        &write,
                    )
                    .await?;
                return applied_or_replayed(outcome, &fingerprint, events, state);
            }
        };
        Ok(Executed {
            version,
            events,
            state,
        })
    }
}

fn applied_or_replayed<A: Aggregate>(
    outcome: ApplyOutcome,
    fingerprint: &str,
    events: Vec<A::Event>,
    state: A,
) -> Result<Executed<A>, ExecError<A::Error>> {
    match outcome {
        ApplyOutcome::Applied { version } => Ok(Executed {
            version,
            events,
            state,
        }),
        ApplyOutcome::Replayed(cached) => replay_cached(cached, fingerprint),
    }
}

fn replay_cached<A: Aggregate>(
    cached: CachedCommand,
    fingerprint: &str,
) -> Result<Executed<A>, ExecError<A::Error>> {
    if cached.fingerprint != fingerprint {
        return Err(ExecError::IdempotencyMismatch);
    }
    let events = serde_json::from_value(cached.events)
        .map_err(|err| ExecError::Corrupt(format!("cached events: {err}")))?;
    let state = serde_json::from_value(cached.state)
        .map_err(|err| ExecError::Corrupt(format!("cached state: {err}")))?;
    Ok(Executed {
        version: cached.version,
        events,
        state,
    })
}

fn event_meta(ctx: &Ctx) -> EventMeta {
    EventMeta {
        actor: ctx.actor.clone(),
        tenant: ctx.tenant.clone(),
        correlation_id: ctx.correlation_id.clone(),
        causation_id: ctx.causation_id.clone(),
    }
}

/// The variant name of an externally tagged enum value that is already serialized.
fn tag_of(payload: &serde_json::Value) -> Option<String> {
    match payload {
        serde_json::Value::String(name) => Some(name.clone()),
        serde_json::Value::Object(map) if map.len() == 1 => map.keys().next().cloned(),
        _ => None,
    }
}

/// Turns one stored event into the current event type, upcasting older schema versions.
/// Takes the event by value so the common path (no upcast) moves the payload instead of
/// copying it.
fn decode_stored<A: Aggregate>(
    declaration: &Declaration,
    stored: EnrichedEvent,
) -> Result<A::Event, ExecError<A::Error>> {
    let current = declaration
        .events
        .iter()
        .find(|event| event.name == stored.event_type);
    let needs_upcast = match current {
        Some(event) => stored.schema_version != event.version,
        None => true,
    };
    let corrupt = |err: &dyn std::fmt::Display| {
        ExecError::Corrupt(format!(
            "event stream v{} ({}): {err}",
            stored.version, stored.event_type
        ))
    };
    if !needs_upcast {
        return serde_json::from_value(stored.payload).map_err(|err| corrupt(&err));
    }
    match triad_core::apply_upcasters(
        declaration,
        &stored.event_type,
        stored.schema_version,
        stored.payload.clone(),
    ) {
        Ok(payload) => serde_json::from_value(payload).map_err(|err| corrupt(&err)),
        Err(upcast_error) => {
            if current.is_some() {
                if let Ok(event) = serde_json::from_value::<A::Event>(stored.payload.clone()) {
                    return Ok(event);
                }
            }
            Err(ExecError::Corrupt(format!(
                "event stream v{} ({}): {upcast_error}. Add #[serde(default)], or EventDecl::version with upcast_from",
                stored.version, stored.event_type
            )))
        }
    }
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
