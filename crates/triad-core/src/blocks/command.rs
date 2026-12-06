//! A command block: one business rule, its route, its rejections and its behaviors.
//!
//! The block is a [`Command`] only after [`.decide`](CommandBuilder::decide). Until then the
//! typestate keeps it off the aggregate.

use std::marker::PhantomData;
use std::sync::{Arc, LazyLock, Mutex};

use serde::Serialize;
use serde_json::Value;

use super::Aggregate;
use super::event::Event;
use crate::DomainError;
use crate::aggregate::Ctx;
use serde::de::DeserializeOwned;

/// Input has not been named yet. [`.decide`](CommandBuilder::decide) is not available.
#[derive(Clone, Copy, Debug)]
pub struct Missing;

/// [`.input`](CommandBuilder::input) has fixed the command body.
#[derive(Clone, Copy, Debug)]
pub struct Set<T>(PhantomData<T>);

/// [`.emits`](CommandBuilder::emits) has fixed the single event `decide` returns.
#[derive(Clone, Copy, Debug)]
pub struct One<T>(PhantomData<T>);

/// More than one [`.emits`](CommandBuilder::emits). `decide` returns a list, checked at run time.
#[derive(Clone, Copy, Debug)]
pub struct Many;

/// A rejection: the error code, the HTTP status and the message callers see.
#[derive(Clone, Debug)]
pub(crate) struct Rejection {
    pub code: String,
    pub status: u16,
    pub message: &'static str,
}

/// One behavior after it has been type-checked.
#[derive(Clone, Debug)]
pub(crate) struct StoredBehavior {
    pub name: String,
    pub given: Vec<Value>,
    pub input: Value,
    pub phrases: Vec<String>,
    pub now_ms: Option<i64>,
    pub actor: Option<String>,
    pub tenant: Option<String>,
    pub source: &'static std::panic::Location<'static>,
}

struct Meta {
    name: &'static str,
    route: Option<String>,
    summary: &'static str,
    description: &'static str,
    rejections: Vec<Rejection>,
    emits: Vec<&'static str>,
}

/// A command that is still being described.
pub struct CommandBuilder<A, I, E> {
    meta: Meta,
    #[allow(clippy::type_complexity)]
    _marker: PhantomData<fn() -> (A, I, E)>,
}

/// A command whose `decide` is set. [`.behaviors`](Command::behaviors) adds its scenarios.
pub struct Command<A: Aggregate, I> {
    pub(crate) name: &'static str,
    pub(crate) route: Option<String>,
    pub(crate) summary: &'static str,
    pub(crate) description: &'static str,
    pub(crate) rejections: Vec<Rejection>,
    pub(crate) emits: Vec<&'static str>,
    pub(crate) behaviors: Vec<StoredBehavior>,
    pub(crate) run: RunFn<A>,
    pub(crate) input_note: Option<String>,
    _input: PhantomData<fn() -> I>,
}

#[allow(type_alias_bounds)]
pub(crate) type RunFn<A: Aggregate> =
    Arc<dyn Fn(&A, Value, &Ctx) -> Result<Vec<A::Event>, RunFailure<A>> + Send + Sync>;

/// Why a typed `decide` did not produce events.
pub(crate) enum RunFailure<A: Aggregate> {
    /// The rule rejected the command.
    Domain(A::Error),
    /// The body was not the command's input, or `decide` emitted an event it does not list.
    Internal(String),
}

impl<A: Aggregate, I> std::fmt::Debug for Command<A, I> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Command")
            .field("name", &self.name)
            .field("route", &self.route)
            .field("emits", &self.emits)
            .finish()
    }
}

/// Starts a command named `name`.
///
/// `name` is the serde wire name (`Withdraw`, not `withdraw`): the catalog, the forms and the
/// compatibility route `POST /{plural}/{id}/commands` all key on it. The gate requires
/// PascalCase.
pub fn command<A: Aggregate>(name: &'static str) -> CommandBuilder<A, Missing, Missing> {
    CommandBuilder {
        meta: Meta {
            name,
            route: None,
            summary: "",
            description: "",
            rejections: Vec::new(),
            emits: Vec::new(),
        },
        _marker: PhantomData,
    }
}

impl<A, I, E> CommandBuilder<A, I, E>
where
    A: Aggregate,
{
    /// `POST` route. The path must contain `{id}`. A command without a route is sent only by a
    /// process.
    #[must_use]
    pub fn post(mut self, path: impl Into<String>) -> Self {
        self.meta.route = Some(path.into());
        self
    }

    /// One-line summary (OpenAPI and the catalog).
    #[must_use]
    pub fn summary(mut self, summary: &'static str) -> Self {
        self.meta.summary = summary;
        self
    }

    /// Longer explanation. This is the catalog doc when it is set.
    #[must_use]
    pub fn description(mut self, description: &'static str) -> Self {
        self.meta.description = description;
        self
    }

    /// An error `decide` may return, the HTTP status it maps to, and the message callers see.
    ///
    /// The code comes from [`crate::DomainError::code`]. A rejection that is not listed here is
    /// a 500 at run time and nothing is saved.
    #[must_use]
    pub fn rejects(mut self, error: A::Error, status: u16, message: &'static str) -> Self {
        self.meta.rejections.push(Rejection {
            code: error.code().to_owned(),
            status,
            message,
        });
        self
    }
}

impl<A, E> CommandBuilder<A, Missing, E>
where
    A: Aggregate,
{
    /// The request body. A scenario's [`.when`](BehaviorDraft::when) must be this type.
    #[must_use]
    pub fn input<I>(self) -> CommandBuilder<A, Set<I>, E>
    where
        I: Serialize + Send + Sync + 'static,
    {
        CommandBuilder {
            meta: self.meta,
            _marker: PhantomData,
        }
    }
}

impl<A, I> CommandBuilder<A, I, Missing>
where
    A: Aggregate,
{
    /// The event `decide` returns. `E` must be one of this aggregate's events.
    #[must_use]
    pub fn emits<Ev>(mut self) -> CommandBuilder<A, I, One<Ev>>
    where
        Ev: Event + Into<A::Event>,
    {
        self.meta.emits.push(Ev::NAME);
        CommandBuilder {
            meta: self.meta,
            _marker: PhantomData,
        }
    }
}

impl<A, I, Ev> CommandBuilder<A, Set<I>, One<Ev>>
where
    A: Aggregate,
    Ev: Event + Into<A::Event> + Send + Sync + 'static,
    I: Serialize + DeserializeOwned + Send + Sync + 'static,
{
    /// Another event this command may emit. `decide` then returns `Vec<A::Event>`, and each
    /// event is checked against the list at run time.
    #[must_use]
    pub fn emits<Ev2>(mut self) -> CommandBuilder<A, Set<I>, Many>
    where
        Ev2: Event + Into<A::Event>,
    {
        self.meta.emits.push(Ev2::NAME);
        CommandBuilder {
            meta: self.meta,
            _marker: PhantomData,
        }
    }

    /// The rule. It returns the event named by [`.emits`](CommandBuilder::emits), or one of the
    /// errors named by [`.rejects`](CommandBuilder::rejects).
    #[must_use]
    pub fn decide<F>(self, decide: F) -> Command<A, I>
    where
        F: Fn(&A, &I) -> Result<Ev, A::Error> + Send + Sync + 'static,
    {
        self.decide_with_ctx(move |state, input, _ctx| decide(state, input))
    }

    /// [`decide`](Self::decide) with the caller-supplied [`Ctx`] (clock, actor, ids).
    #[must_use]
    pub fn decide_with_ctx<F>(self, decide: F) -> Command<A, I>
    where
        F: Fn(&A, &I, &Ctx) -> Result<Ev, A::Error> + Send + Sync + 'static,
    {
        let note = register_input::<I>(self.meta.name);
        let allowed = self.meta.emits.clone();
        let run: RunFn<A> = Arc::new(move |state, input, ctx| {
            let typed: I = serde_json::from_value(input).map_err(|error| {
                RunFailure::Internal(format!("input was not the command body: {error}"))
            })?;
            match decide(state, &typed, ctx) {
                Ok(event) => {
                    let event = event.into();
                    let value = serde_json::to_value(&event).map_err(|error| {
                        RunFailure::Internal(format!("emitted event did not serialize: {error}"))
                    })?;
                    let name = super::phrase::event_name(&value).unwrap_or("");
                    if !allowed.contains(&name) {
                        return Err(RunFailure::Internal(format!(
                            "emitted `{name}`, which this command does not list in .emits()"
                        )));
                    }
                    Ok(vec![event])
                }
                Err(error) => Err(RunFailure::Domain(error)),
            }
        });
        finish(self.meta, run, note)
    }
}

impl<A, I> CommandBuilder<A, Set<I>, Many>
where
    A: Aggregate,
    I: Serialize + DeserializeOwned + Send + Sync + 'static,
{
    /// Another event this command may emit.
    #[must_use]
    pub fn emits<Ev>(mut self) -> Self
    where
        Ev: Event + Into<A::Event>,
    {
        self.meta.emits.push(Ev::NAME);
        self
    }

    /// The rule, returning every event it emits. Each one must be listed with [`.emits`](Self::emits).
    #[must_use]
    pub fn decide<F>(self, decide: F) -> Command<A, I>
    where
        F: Fn(&A, &I) -> Result<Vec<A::Event>, A::Error> + Send + Sync + 'static,
    {
        self.decide_with_ctx(move |state, input, _ctx| decide(state, input))
    }

    /// [`decide`](Self::decide) with the caller-supplied [`Ctx`].
    #[must_use]
    pub fn decide_with_ctx<F>(self, decide: F) -> Command<A, I>
    where
        F: Fn(&A, &I, &Ctx) -> Result<Vec<A::Event>, A::Error> + Send + Sync + 'static,
    {
        let note = register_input::<I>(self.meta.name);
        let allowed = self.meta.emits.clone();
        let run: RunFn<A> = Arc::new(move |state, input, ctx| {
            let typed: I = serde_json::from_value(input).map_err(|error| {
                RunFailure::Internal(format!("input was not the command body: {error}"))
            })?;
            match decide(state, &typed, ctx) {
                Ok(events) => {
                    for event in &events {
                        let value = serde_json::to_value(event).map_err(|error| {
                            RunFailure::Internal(format!(
                                "emitted event did not serialize: {error}"
                            ))
                        })?;
                        let name = super::phrase::event_name(&value).unwrap_or("");
                        if !allowed.contains(&name) {
                            return Err(RunFailure::Internal(format!(
                                "emitted `{name}`, which this command does not list in .emits()"
                            )));
                        }
                    }
                    Ok(events)
                }
                Err(error) => Err(RunFailure::Domain(error)),
            }
        });
        finish(self.meta, run, note)
    }
}

fn finish<A, I>(meta: Meta, run: RunFn<A>, input_note: Option<String>) -> Command<A, I>
where
    A: Aggregate,
{
    Command {
        name: meta.name,
        route: meta.route,
        summary: meta.summary,
        description: meta.description,
        rejections: meta.rejections,
        emits: meta.emits,
        behaviors: Vec::new(),
        run,
        input_note,
        _input: PhantomData,
    }
}

impl<A, I> Command<A, I>
where
    A: Aggregate,
    I: Serialize + 'static,
{
    /// Scenarios for this command. `scenario("name")` starts one; [`.when`](BehaviorDraft::when)
    /// takes this command's input.
    #[must_use]
    #[track_caller]
    pub fn behaviors<F>(mut self, build: F) -> Self
    where
        F: Fn(&dyn Fn(&str) -> BehaviorDraft<A, I>) -> Vec<Behavior<A, I>>,
    {
        let source = std::panic::Location::caller();
        let start = |name: &str| BehaviorDraft::new(name);
        // Each scenario's own first line (its `given_events` or `when`), else this call.
        self.behaviors = build(&start)
            .into_iter()
            .map(|behavior| {
                let own = behavior.source;
                let mut stored = StoredBehavior::from(behavior);
                stored.source = own.unwrap_or(source);
                stored
            })
            .collect();
        self
    }
}

/// A behavior before [`.when`](BehaviorDraft::when).
pub struct BehaviorDraft<A, I> {
    name: String,
    source: Option<&'static std::panic::Location<'static>>,
    given: Vec<Value>,
    now_ms: Option<i64>,
    actor: Option<String>,
    tenant: Option<String>,
    _marker: PhantomData<fn() -> (A, I)>,
}

/// A behavior that has a command and is collecting phrases.
pub struct Behavior<A, I> {
    name: String,
    source: Option<&'static std::panic::Location<'static>>,
    given: Vec<Value>,
    input: Value,
    phrases: Vec<String>,
    now_ms: Option<i64>,
    actor: Option<String>,
    tenant: Option<String>,
    _marker: PhantomData<fn() -> (A, I)>,
}

impl<A, I> BehaviorDraft<A, I>
where
    A: Aggregate,
{
    fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            source: None,
            given: Vec::new(),
            now_ms: None,
            actor: None,
            tenant: None,
            _marker: PhantomData,
        }
    }

    /// Events already in the stream. Mixed payloads each need `.into()` so the list is one event type.
    #[must_use]
    #[track_caller]
    pub fn given_events(mut self, events: impl IntoIterator<Item = A::Event>) -> Self
    where
        A::Event: Serialize,
    {
        self.source.get_or_insert(std::panic::Location::caller());
        for event in events {
            match serde_json::to_value(&event) {
                Ok(value) => self.given.push(value),
                Err(error) => self.given.push(serde_json::json!({
                    "serialization_error": error.to_string()
                })),
            }
        }
        self
    }

    /// Clock passed to `decide` for this behavior.
    #[must_use]
    #[track_caller]
    pub fn at(mut self, now_ms: i64) -> Self {
        self.source.get_or_insert(std::panic::Location::caller());
        self.now_ms = Some(now_ms);
        self
    }

    /// Actor passed to `decide` for this behavior.
    #[must_use]
    #[track_caller]
    pub fn as_actor(mut self, actor: impl Into<String>) -> Self {
        self.source.get_or_insert(std::panic::Location::caller());
        self.actor = Some(actor.into());
        self
    }

    /// Tenant passed to `decide` for this behavior. Pawtrace stores the staff role here.
    #[must_use]
    #[track_caller]
    pub fn as_tenant(mut self, tenant: impl Into<String>) -> Self {
        self.source.get_or_insert(std::panic::Location::caller());
        self.tenant = Some(tenant.into());
        self
    }

    /// The command body. The type is this command's input, so another command's body is a
    /// compile error.
    #[must_use]
    #[track_caller]
    pub fn when(self, input: I) -> Behavior<A, I>
    where
        I: Serialize,
    {
        let input = serde_json::to_value(&input).unwrap_or_else(
            |error| serde_json::json!({ "serialization_error": error.to_string() }),
        );
        Behavior {
            name: self.name,
            source: Some(self.source.unwrap_or(std::panic::Location::caller())),
            given: self.given,
            input,
            phrases: Vec::new(),
            now_ms: self.now_ms,
            actor: self.actor,
            tenant: self.tenant,
            _marker: PhantomData,
        }
    }
}

impl<A, I> Behavior<A, I> {
    /// The first phrase. See [`super::phrase::TABLE`].
    #[must_use]
    pub fn then(mut self, phrase: impl Into<String>) -> Self {
        self.phrases.push(phrase.into());
        self
    }

    /// Another phrase, same as [`then`](Self::then).
    #[must_use]
    pub fn and(self, phrase: impl Into<String>) -> Self {
        self.then(phrase)
    }

    /// Records `command emits <E::NAME>` from the event type.
    ///
    /// The compiler sees the event. The gate and the phrase checker see the canonical phrase,
    /// so a typo in a hand-written string cannot be counted as that event.
    #[must_use]
    pub fn then_emits<E: Event>(self) -> Self {
        self.and_emits::<E>()
    }

    /// Another [`then_emits`](Self::then_emits).
    #[must_use]
    pub fn and_emits<E: Event>(mut self) -> Self {
        self.phrases.push(format!("command emits {}", E::NAME));
        self
    }

    /// Records `command is rejected with <code>` from [`DomainError::code`](crate::DomainError::code).
    #[must_use]
    pub fn then_rejected(self, error: impl DomainError) -> Self {
        self.and_rejected(error)
    }

    /// Another [`then_rejected`](Self::then_rejected).
    #[must_use]
    pub fn and_rejected(mut self, error: impl DomainError) -> Self {
        self.phrases
            .push(format!("command is rejected with {}", error.code()));
        self
    }

    /// Records `response status is <status>`. The number is the assertion, not a substring.
    #[must_use]
    pub fn then_status(self, status: u16) -> Self {
        self.and_status(status)
    }

    /// Another [`then_status`](Self::then_status).
    #[must_use]
    pub fn and_status(mut self, status: u16) -> Self {
        self.phrases.push(format!("response status is {status}"));
        self
    }

    /// Records `event has <path> <value>`. `value` is rendered the way the phrase parser reads it.
    #[must_use]
    pub fn then_event_has(self, path: &str, value: impl Serialize) -> Self {
        self.field_phrase("event has", path, value)
    }

    /// Another [`then_event_has`](Self::then_event_has).
    #[must_use]
    pub fn and_event_has(self, path: &str, value: impl Serialize) -> Self {
        self.then_event_has(path, value)
    }

    /// Records `state has <path> <value>`.
    #[must_use]
    pub fn then_state_has(self, path: &str, value: impl Serialize) -> Self {
        self.field_phrase("state has", path, value)
    }

    /// Another [`then_state_has`](Self::then_state_has).
    #[must_use]
    pub fn and_state_has(self, path: &str, value: impl Serialize) -> Self {
        self.then_state_has(path, value)
    }

    fn field_phrase(mut self, kind: &str, path: &str, value: impl Serialize) -> Self {
        let rendered = serde_json::to_value(&value)
            .ok()
            .as_ref()
            .and_then(super::phrase::format_phrase_value);
        match rendered {
            Some(text) if super::phrase::parse(&format!("{kind} {path} {text}")).is_ok() => {
                self.phrases.push(format!("{kind} {path} {text}"));
            }
            _ => {
                // An unparsable phrase fails the scenario and lists the table.
                self.phrases.push(format!("{kind} {path} <value>"));
            }
        }
        self
    }
}

impl<A, I> From<Behavior<A, I>> for StoredBehavior {
    fn from(behavior: Behavior<A, I>) -> Self {
        Self {
            name: behavior.name,
            given: behavior.given,
            input: behavior.input,
            phrases: behavior.phrases,
            now_ms: behavior.now_ms,
            actor: behavior.actor,
            tenant: behavior.tenant,
            source: std::panic::Location::caller(),
        }
    }
}

static INPUTS: LazyLock<Mutex<std::collections::HashMap<std::any::TypeId, &'static str>>> =
    LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));

fn register_input<I: 'static>(name: &'static str) -> Option<String> {
    let mut inputs = INPUTS.lock().expect("command input map");
    if let Some(existing) = inputs.insert(std::any::TypeId::of::<I>(), name) {
        if existing != name {
            return Some(format!(
                "input type `{}` is already the body of command `{existing}`; a process picks a command by its input type, so two commands cannot share one",
                std::any::type_name::<I>()
            ));
        }
    }
    None
}

/// The command name registered for this input type, if a block has called `.input::<I>()`.
pub fn command_name<I: 'static>() -> Option<&'static str> {
    INPUTS
        .lock()
        .expect("command input map")
        .get(&std::any::TypeId::of::<I>())
        .copied()
}
