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
/// here or inside the command, which keeps `decide` pure. `#[non_exhaustive]`: M1 adds fields
/// (aggregate id, tenant, correlation id), so build values with [`Ctx::new`] / [`Ctx::default`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Ctx {
    /// Milliseconds since the Unix epoch, as seen by the caller.
    pub now_ms: i64,
    /// Authenticated actor, if any.
    pub actor: Option<String>,
}

impl Ctx {
    /// A context at the given time with no actor.
    pub fn new(now_ms: i64) -> Self {
        Self {
            now_ms,
            actor: None,
        }
    }

    /// Sets the actor.
    #[must_use]
    pub fn with_actor(mut self, actor: impl Into<String>) -> Self {
        self.actor = Some(actor.into());
        self
    }
}

/// A domain error with a stable machine-readable code.
pub trait DomainError: std::error::Error + Send + Sync + 'static {
    /// Stable code, e.g. `account.insufficient_funds`. Must be listed in the declaration.
    fn code(&self) -> &'static str;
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
}

/// Declared event.
#[derive(Clone, Debug, Default)]
pub struct EventDecl {
    /// Variant name of the event enum.
    pub name: &'static str,
    /// Human explanation.
    pub doc: &'static str,
    /// Schema version of this event (bump on breaking change).
    pub version: u32,
}

impl EventDecl {
    /// Starts a declaration for the event variant `name` at version 1.
    pub fn new(name: &'static str) -> Self {
        Self {
            name,
            doc: "",
            version: 1,
        }
    }
    /// Sets the doc string.
    pub fn doc(mut self, doc: &'static str) -> Self {
        self.doc = doc;
        self
    }
    /// Sets the event schema version.
    pub fn version(mut self, version: u32) -> Self {
        self.version = version;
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
