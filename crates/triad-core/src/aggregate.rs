//! The aggregate contract: pure `decide` and `evolve`, plus declarations.

use std::fmt::{Debug, Display};
use std::hash::Hash;
use std::str::FromStr;

use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::scenario::Scenario;

/// Deterministic inputs the caller supplies to `decide`.
///
/// Anything non-deterministic (clock, randomness, ids) is decided by the caller and passed in
/// here or inside the command, which keeps `decide` pure. `#[non_exhaustive]`: further fields
/// may be added, so build values with [`Ctx::new`] / [`Ctx::default`] and the `with_*` methods.
///
/// `tenant`, `aggregate_id`, `correlation_id` and `causation_id` are optional context the edge
/// fills in. The runtime copies them onto stored events, and sets `aggregate_id` from the id it
/// was called with when the caller left it empty, so `decide` can see its own id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Ctx {
    /// Milliseconds since the Unix epoch, as seen by the caller.
    pub now_ms: i64,
    /// Authenticated actor, if any. The HTTP `x-actor` header is not authenticated by itself.
    pub actor: Option<String>,
    /// Tenant the caller is acting in, when the service is multi-tenant.
    pub tenant: Option<String>,
    /// Id of the aggregate instance the command targets.
    pub aggregate_id: Option<String>,
    /// Id that ties this command to the rest of a request or business process.
    pub correlation_id: Option<String>,
    /// Id of the event or command that caused this one, when a policy dispatched it.
    pub causation_id: Option<String>,
}

impl Ctx {
    /// A context at the given time with no actor.
    pub fn new(now_ms: i64) -> Self {
        Self {
            now_ms,
            actor: None,
            tenant: None,
            aggregate_id: None,
            correlation_id: None,
            causation_id: None,
        }
    }

    /// Sets the actor.
    #[must_use]
    pub fn with_actor(mut self, actor: impl Into<String>) -> Self {
        self.actor = Some(actor.into());
        self
    }

    /// Sets the tenant.
    #[must_use]
    pub fn with_tenant(mut self, tenant: impl Into<String>) -> Self {
        self.tenant = Some(tenant.into());
        self
    }

    /// Sets the aggregate id.
    #[must_use]
    pub fn with_aggregate_id(mut self, id: impl Into<String>) -> Self {
        self.aggregate_id = Some(id.into());
        self
    }

    /// Sets the correlation id.
    #[must_use]
    pub fn with_correlation_id(mut self, id: impl Into<String>) -> Self {
        self.correlation_id = Some(id.into());
        self
    }

    /// Sets the causation id.
    #[must_use]
    pub fn with_causation_id(mut self, id: impl Into<String>) -> Self {
        self.causation_id = Some(id.into());
        self
    }
}

/// Rewrites one stored event payload into a newer schema.
///
/// The function receives the full externally tagged JSON (`{"TrialStarted": {..}}`) and returns
/// the same shape at `to_version`. It must be pure. A panic is reported as corrupt data.
pub type UpcastFn = fn(Value) -> Result<Value, String>;

/// One step of an event upcaster chain. Build it with [`EventDecl::upcast_from`] or
/// [`EventDecl::upcast_renamed_from`]; those set `to_version` to `from_version + 1`.
#[derive(Clone, Copy)]
pub struct UpcastStep {
    /// Wire name of the stored event this step reads (the current name, or the name before a rename).
    pub from_name: &'static str,
    /// Schema version this step reads.
    pub from_version: u32,
    /// Schema version of the payload the function returns. The chain stops when this equals the
    /// event's declared [`EventDecl::version`].
    pub to_version: u32,
    /// Pure rewrite of the full event JSON.
    pub apply: UpcastFn,
}

impl std::fmt::Debug for UpcastStep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UpcastStep")
            .field("from_name", &self.from_name)
            .field("from_version", &self.from_version)
            .field("to_version", &self.to_version)
            .field("apply", &"<fn>")
            .finish()
    }
}

/// A domain error with a stable machine-readable code.
pub trait DomainError: std::error::Error + Send + Sync + 'static {
    /// Stable code, e.g. `account.insufficient_funds`. Must be listed in the declaration.
    fn code(&self) -> &'static str;
}

/// Wire names of a command or event enum. Implement it with `#[derive(Variants)]`.
///
/// The derive also adds one constant per variant (`TaskEvent::COMPLETED == "Completed"`), so a
/// declaration can say `.emits([TaskEvent::COMPLETED])` and a typo fails to compile.
pub trait Variants {
    /// Every variant's serde wire name, in declaration order.
    const NAMES: &'static [&'static str];
    /// The wire name of this value's variant, without serializing it.
    fn variant(&self) -> &'static str;
    /// The first paragraph of the doc comment on the variant named `name` (empty if none).
    fn doc(name: &str) -> &'static str;
}

/// Every error code of an error enum with its declaration. Implement it with
/// `#[derive(DomainError)]` and `#[triad(code = "..", http = .., hint = "..")]` on each variant.
pub trait ErrorCodes: DomainError {
    /// Every code, in declaration order.
    const CODES: &'static [&'static str];
    /// One [`ErrorDecl`] per code, with the HTTP status and hint from the attributes.
    fn error_decls() -> Vec<ErrorDecl>;
}

/// How an aggregate is persisted. Chosen at registration, not in the domain crate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Persistence {
    /// Events are the source of truth; state is a fold.
    EventSourced,
    /// The state row is the source of truth; events go to an outbox.
    StateStored,
}

/// A named invariant over aggregate state. Non-capturing, so it can be listed and reused.
pub struct Invariant<A> {
    /// Stable id.
    pub id: &'static str,
    /// Human explanation; appears in the catalog.
    pub doc: &'static str,
    /// Returns `true` when the state is valid.
    pub holds: fn(&A) -> bool,
}

impl<A> Clone for Invariant<A> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<A> Copy for Invariant<A> {}

impl<A> Invariant<A> {
    /// Creates an invariant.
    pub const fn new(id: &'static str, doc: &'static str, holds: fn(&A) -> bool) -> Self {
        Self { id, doc, holds }
    }
}

/// An invariant that did not hold after folding an event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvariantViolation {
    /// The invariant id.
    pub invariant: &'static str,
    /// Zero-based index of the event after which it failed (`None` = initial state).
    pub after_event: Option<usize>,
}

/// Declared command: what it may emit and which errors it may return.
#[derive(Clone, Debug, Default)]
pub struct CommandDecl {
    /// Variant name of the command enum.
    pub name: &'static str,
    /// Human explanation.
    pub doc: &'static str,
    /// Event variant names this command may emit.
    pub emits: Vec<&'static str>,
    /// Error codes this command may return.
    pub errors: Vec<&'static str>,
    /// One-line summary. Empty for a hand-written declaration.
    #[doc(hidden)]
    pub summary: &'static str,
    /// HTTP path of this command's own route (`/accounts/{id}/withdraw`). `None` keeps the
    /// compatibility route only.
    pub route: Option<String>,
}

impl CommandDecl {
    /// Starts a declaration for the command variant `name`.
    pub fn new(name: &'static str) -> Self {
        Self {
            name,
            ..Self::default()
        }
    }
    /// Sets the doc string.
    pub fn doc(mut self, doc: &'static str) -> Self {
        self.doc = doc;
        self
    }
    /// Declares the events this command may emit (repeated calls extend; accepts arrays,
    /// slices of `&'static str` and shared consts).
    pub fn emits(mut self, events: impl IntoIterator<Item = &'static str>) -> Self {
        self.emits.extend(events);
        self
    }
    /// Declares the error codes this command may return.
    pub fn errors(mut self, codes: impl IntoIterator<Item = &'static str>) -> Self {
        self.errors.extend(codes);
        self
    }

    /// Sets the one-line summary. The catalog doc stays [`doc`](Self::doc) when that is set.
    #[must_use]
    pub fn summary(mut self, summary: &'static str) -> Self {
        self.summary = summary;
        self
    }

    /// Sets this command's own `POST` route. The generic `POST /{base}/{id}/commands` route
    /// stays either way.
    #[must_use]
    pub fn route(mut self, route: impl Into<String>) -> Self {
        self.route = Some(route.into());
        self
    }
}

/// Declared event.
#[derive(Clone, Debug, Default)]
pub struct EventDecl {
    /// Variant name of the event enum.
    pub name: &'static str,
    /// Human explanation.
    pub doc: &'static str,
    /// Schema version of this event. Bump it when a stored payload would no longer deserialize,
    /// and register an [`UpcastStep`] for every older version that may already be stored.
    pub version: u32,
    /// Upcasters from older stored payloads (and from a previous wire name, after a rename).
    pub upcasters: Vec<UpcastStep>,
}

impl EventDecl {
    /// Starts a declaration for the event variant `name` at version 1.
    pub fn new(name: &'static str) -> Self {
        Self {
            name,
            doc: "",
            version: 1,
            upcasters: Vec::new(),
        }
    }
    /// Sets the doc string.
    pub fn doc(mut self, doc: &'static str) -> Self {
        self.doc = doc;
        self
    }
    /// Sets the event schema version.
    ///
    /// New events are stored at this version. Payloads stored at an older version are passed
    /// through the upcasters before they are deserialized.
    pub fn version(mut self, version: u32) -> Self {
        self.version = version;
        self
    }

    /// Rewrites a stored payload of this event at `from_version` into `from_version + 1`.
    ///
    /// `apply` receives and returns the full externally tagged JSON. Call this once per stored
    /// version the chain must cross (`1 → 2`, then `2 → 3`). The gate treats a new required
    /// field or a type change as safe only when the chain reaches [`version`](Self::version)
    /// from the previously released version. A `#[serde(default)]` (so the field is not
    /// required) needs no upcaster and no version bump.
    #[must_use]
    pub fn upcast_from(mut self, from_version: u32, apply: UpcastFn) -> Self {
        let to_version = from_version.saturating_add(1);
        self.upcasters.push(UpcastStep {
            from_name: self.name,
            from_version,
            to_version,
            apply,
        });
        self
    }

    /// Like [`upcast_from`](Self::upcast_from), but the stored event used the wire name `old_name`
    /// (a rename or a split). `apply` must return JSON tagged with this event's current name.
    #[must_use]
    pub fn upcast_renamed_from(
        mut self,
        old_name: &'static str,
        from_version: u32,
        apply: UpcastFn,
    ) -> Self {
        let to_version = from_version.saturating_add(1);
        self.upcasters.push(UpcastStep {
            from_name: old_name,
            from_version,
            to_version,
            apply,
        });
        self
    }
}

/// Declared error.
#[derive(Clone, Debug, Default)]
pub struct ErrorDecl {
    /// Stable error code.
    pub code: &'static str,
    /// Suggested HTTP status when exposed over HTTP.
    pub http: Option<u16>,
    /// What a caller (or an agent) should do next.
    pub hint: &'static str,
}

impl ErrorDecl {
    /// Starts a declaration for the error `code`.
    pub fn new(code: &'static str) -> Self {
        Self {
            code,
            ..Self::default()
        }
    }
    /// Sets the HTTP status.
    pub fn http(mut self, status: u16) -> Self {
        self.http = Some(status);
        self
    }
    /// Sets the hint.
    pub fn hint(mut self, hint: &'static str) -> Self {
        self.hint = hint;
        self
    }
}

/// Everything declared about an aggregate's public behaviour.
#[derive(Clone, Debug, Default)]
pub struct Declaration {
    /// Aggregate-level explanation.
    pub doc: &'static str,
    /// Commands.
    pub commands: Vec<CommandDecl>,
    /// Events.
    pub events: Vec<EventDecl>,
    /// Errors.
    pub errors: Vec<ErrorDecl>,
    /// Queries this aggregate declares. A query reads a projection; it is not a command.
    pub queries: Vec<crate::query::QueryDecl>,
}

impl Declaration {
    /// Empty declaration.
    pub fn new() -> Self {
        Self::default()
    }
    /// Sets the aggregate doc.
    pub fn doc(mut self, doc: &'static str) -> Self {
        self.doc = doc;
        self
    }
    /// Adds a command.
    pub fn command(mut self, command: CommandDecl) -> Self {
        self.commands.push(command);
        self
    }
    /// Adds an event.
    pub fn event(mut self, event: EventDecl) -> Self {
        self.events.push(event);
        self
    }
    /// Adds an error.
    pub fn error(mut self, error: ErrorDecl) -> Self {
        self.errors.push(error);
        self
    }

    /// Adds a query that reads a projection. The gate asks for a scenario.
    #[must_use]
    pub fn query(mut self, query: crate::query::QueryDecl) -> Self {
        self.queries.push(query);
        self
    }

    /// Declares every variant of the event enum `E` that is not declared yet, with the variant's
    /// doc comment as its doc.
    ///
    /// Declare events that need a [`version`](EventDecl::version) or upcasters with
    /// [`event`](Self::event) first; `events_of` then fills in the rest.
    #[must_use]
    pub fn events_of<E: Variants>(mut self) -> Self {
        for name in E::NAMES {
            if !self.events.iter().any(|e| e.name == *name) {
                self.events.push(EventDecl::new(name).doc(E::doc(name)));
            }
        }
        self
    }

    /// Declares every error of `E` that is not declared yet, with the HTTP status and hint from
    /// its `#[triad(..)]` attribute.
    #[must_use]
    pub fn errors_of<E: ErrorCodes>(mut self) -> Self {
        for decl in E::error_decls() {
            if !self.errors.iter().any(|e| e.code == decl.code) {
                self.errors.push(decl);
            }
        }
        self
    }

    /// Fills in the doc of every declared command whose doc is empty from the doc comment on its
    /// variant in `C`. Call it after the commands are declared.
    #[must_use]
    pub fn command_docs_of<C: Variants>(mut self) -> Self {
        for command in &mut self.commands {
            if command.doc.is_empty() {
                command.doc = C::doc(command.name);
            }
        }
        self
    }
}

/// A DDD aggregate expressed as a decider.
///
/// Commands and events must be enums using serde's default (externally tagged)
/// representation; the variant name is the serde wire name (see [`crate::naming`]).
/// Everything is `Send + Sync + 'static` so the M1 async runtime can hold them across `.await`.
pub trait Aggregate:
    Clone + Debug + PartialEq + Serialize + DeserializeOwned + Send + Sync + 'static
{
    /// Stable aggregate name used in the catalog and in stream keys (`"{NAME}/{id}"`).
    const NAME: &'static str;
    /// Aggregate identity. Minted at the edge (never by `decide`); the catalog lists its schema.
    type Id: Clone
        + Debug
        + Eq
        + Hash
        + Display
        + FromStr<Err: Display>
        + Serialize
        + DeserializeOwned
        + JsonSchema
        + Send
        + Sync
        + 'static;
    /// Command enum.
    type Command: Clone
        + Debug
        + PartialEq
        + Serialize
        + DeserializeOwned
        + JsonSchema
        + Send
        + Sync
        + 'static;
    /// Event enum.
    type Event: Clone
        + Debug
        + PartialEq
        + Serialize
        + DeserializeOwned
        + JsonSchema
        + Send
        + Sync
        + 'static;
    /// Error enum (public API: serialized into problem+json and described in the catalog).
    type Error: DomainError + Serialize + JsonSchema;

    /// The state before any event. Model lifecycle explicitly (`Status::New`, or an enum with a
    /// `New` variant) rather than with `Option`.
    fn initial() -> Self;

    /// Pure decision. No clocks, randomness, I/O: use `ctx` and the command for inputs.
    ///
    /// # Errors
    /// Returns a domain error when the command is rejected.
    fn decide(&self, command: &Self::Command, ctx: &Ctx) -> Result<Vec<Self::Event>, Self::Error>;

    /// Pure, total fold step. Replay must never fail; use [`Invariant`]s to detect bad history.
    fn evolve(&mut self, event: &Self::Event);

    /// What this aggregate publicly declares (docs, commands, events, errors).
    fn declaration() -> Declaration;

    /// Invariants that must hold after every event.
    fn invariants() -> Vec<Invariant<Self>> {
        Vec::new()
    }

    /// Optional JSON Schema of the state (state is internal; opt in with
    /// `Some(triad_core::schema_for::<Self>())` when `Self: JsonSchema`).
    fn state_schema() -> Option<Value> {
        None
    }

    /// Problems found while a block aggregate was built (duplicate command, route without
    /// `{id}`). Empty for a hand-written aggregate. `App::aggregate` records them.
    fn registration_notes() -> Vec<String> {
        Vec::new()
    }

    /// Folds `events` into the initial state, checking invariants before and after each event.
    ///
    /// # Errors
    /// Returns the first violated invariant.
    fn replay_checked(events: &[Self::Event]) -> Result<Self, InvariantViolation> {
        let invariants = Self::invariants();
        let mut state = Self::initial();
        check_invariants(&state, &invariants, None)?;
        for (index, event) in events.iter().enumerate() {
            state.evolve(event);
            check_invariants(&state, &invariants, Some(index))?;
        }
        Ok(state)
    }
}

pub(crate) fn check_invariants<A>(
    state: &A,
    invariants: &[Invariant<A>],
    after_event: Option<usize>,
) -> Result<(), InvariantViolation> {
    match invariants.iter().find(|inv| !(inv.holds)(state)) {
        Some(inv) => Err(InvariantViolation {
            invariant: inv.id,
            after_event,
        }),
        None => Ok(()),
    }
}

/// An aggregate that ships its executable examples.
pub trait Spec: Aggregate {
    /// Scenarios: given events, when a command, then events / error / state.
    fn scenarios() -> Vec<Scenario<Self>>;

    /// Starts a scenario for `Self`. Prefer `Self::scenario("..")` over `Scenario::new("..")`
    /// inside [`Spec::scenarios`]: it pins the aggregate type, so closures passed to
    /// `then_state` can infer their argument type.
    #[track_caller]
    fn scenario(name: impl Into<String>) -> Scenario<Self> {
        Scenario::new(name)
    }
}
