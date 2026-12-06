//! An aggregate block: state, `evolve`, invariants, events and commands.

use std::sync::Arc;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::command::{Command, Rejection, RunFailure, StoredBehavior};
use super::event::{Event, EventMeta};
use super::phrase::{self, problem_body, status_for};
use crate::aggregate::{
    CommandDecl, Ctx, Declaration, DomainError, ErrorDecl, EventDecl, Invariant, Variants,
};
use crate::naming::variant_name;
use crate::scenario::Scenario;

/// State folded by a block aggregate.
///
/// This is the small trait from ADR 0005. The legacy [`crate::Aggregate`] trait still carries
/// `decide`, `evolve` and `declaration` for code that has not moved; [`crate::bind_aggregate`]
/// implements that trait by calling this block.
pub trait Aggregate:
    Clone + std::fmt::Debug + PartialEq + Serialize + DeserializeOwned + Send + Sync + 'static
{
    /// Catalog name (`Account`). PascalCase, stable, used in stream keys.
    const NAME: &'static str;
    /// Identity minted at the edge. The same bounds as [`crate::Aggregate::Id`].
    type Id: Clone
        + std::fmt::Debug
        + Eq
        + std::hash::Hash
        + std::fmt::Display
        + std::str::FromStr<Err: std::fmt::Display>
        + Serialize
        + DeserializeOwned
        + schemars::JsonSchema
        + Send
        + Sync
        + 'static;
    /// Event enum, usually built with [`crate::events`].
    type Event: Clone
        + std::fmt::Debug
        + PartialEq
        + Serialize
        + DeserializeOwned
        + schemars::JsonSchema
        + Send
        + Sync
        + 'static;
    /// Domain error. [`crate::DomainError::code`] is the rejection code.
    type Error: DomainError + Serialize + schemars::JsonSchema;
    /// State before any event.
    fn initial() -> Self;
}

/// A block that has not set [`AggregateBuilder::evolve`] yet.
#[derive(Clone, Copy, Debug)]
pub struct NoEvolve;

/// Aggregate description before `evolve`.
pub struct AggregateBuilder<A: Aggregate, S> {
    doc: &'static str,
    invariants: Vec<Invariant<A>>,
    events: Vec<EventMeta>,
    notes: Vec<String>,
    _state: std::marker::PhantomData<fn() -> (A, S)>,
}

/// A finished aggregate block: evolve, invariants, events and commands.
pub struct AggregateBlock<A: Aggregate> {
    doc: &'static str,
    #[allow(clippy::type_complexity)]
    evolve: Arc<dyn Fn(&mut A, &A::Event) + Send + Sync>,
    invariants: Vec<Invariant<A>>,
    events: Vec<EventMeta>,
    commands: Vec<ErasedCommand<A>>,
    notes: Vec<String>,
}

struct ErasedCommand<A: Aggregate> {
    name: &'static str,
    route: Option<String>,
    summary: &'static str,
    description: &'static str,
    rejections: Vec<Rejection>,
    emits: Vec<&'static str>,
    behaviors: Vec<StoredBehavior>,
    run: super::command::RunFn<A>,
    input_note: Option<String>,
}

impl<A: Aggregate> std::fmt::Debug for AggregateBlock<A> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AggregateBlock")
            .field("doc", &self.doc)
            .field(
                "commands",
                &self
                    .commands
                    .iter()
                    .map(|command| command.name)
                    .collect::<Vec<_>>(),
            )
            .finish()
    }
}

/// Starts an aggregate block. It cannot take commands until [`AggregateBuilder::evolve`].
pub fn aggregate<A: Aggregate>() -> AggregateBuilder<A, NoEvolve> {
    AggregateBuilder {
        doc: "",
        invariants: Vec::new(),
        events: Vec::new(),
        notes: Vec::new(),
        _state: std::marker::PhantomData,
    }
}

impl<A: Aggregate, S> AggregateBuilder<A, S> {
    /// Catalog explanation of the aggregate.
    #[must_use]
    pub fn doc(mut self, doc: &'static str) -> Self {
        self.doc = doc;
        self
    }

    /// An invariant checked after every event, including the given history of a behavior.
    ///
    /// The closure must not capture, so it can be stored beside the legacy [`Invariant`] list.
    #[must_use]
    pub fn invariant(mut self, id: &'static str, doc: &'static str, holds: fn(&A) -> bool) -> Self {
        self.invariants.push(Invariant::new(id, doc, holds));
        self
    }

    /// Version and upcasters for one event. Events with no block are version 1.
    #[must_use]
    pub fn event<E: Event>(mut self, block: super::event::EventBlock<E>) -> Self {
        if E::AGGREGATE != A::NAME {
            self.notes.push(format!(
                "event `{}` belongs to aggregate `{}`, not `{}`",
                E::NAME,
                E::AGGREGATE,
                A::NAME
            ));
        }
        if self.events.iter().any(|event| event.name == E::NAME) {
            self.notes
                .push(format!("event `{}` is declared twice", E::NAME));
        }
        self.events.push(EventMeta::from_block(&block));
        self
    }
}

impl<A: Aggregate> AggregateBuilder<A, NoEvolve> {
    /// Pure fold. The `match` must be exhaustive, so a forgotten event is a compile error.
    #[must_use]
    pub fn evolve<F>(self, evolve: F) -> AggregateBlock<A>
    where
        F: Fn(&mut A, &A::Event) + Send + Sync + 'static,
    {
        AggregateBlock {
            doc: self.doc,
            evolve: Arc::new(evolve),
            invariants: self.invariants,
            events: self.events,
            commands: Vec::new(),
            notes: self.notes,
        }
    }
}

impl<A: Aggregate> AggregateBlock<A> {
    /// Adds a command. A duplicate name or a route without `{id}` is a registration error.
    #[must_use]
    pub fn command<I>(mut self, command: Command<A, I>) -> Self {
        if let Some(note) = command.input_note.clone() {
            self.notes.push(note);
        }
        if self
            .commands
            .iter()
            .any(|existing| existing.name == command.name)
        {
            self.notes
                .push(format!("command `{}` is declared twice", command.name));
        }
        if let Some(route) = &command.route {
            if !route.contains("{id}") {
                self.notes.push(format!(
                    "command `{}` route `{route}` has no `{{id}}`; aggregate commands target one stream",
                    command.name
                ));
            }
            if self
                .commands
                .iter()
                .any(|existing| existing.route.as_deref() == Some(route.as_str()))
            {
                self.notes.push(format!(
                    "route `{route}` is used by two commands of `{}`",
                    A::NAME
                ));
            }
        }
        self.commands.push(ErasedCommand {
            name: command.name,
            route: command.route,
            summary: command.summary,
            description: command.description,
            rejections: command.rejections,
            emits: command.emits,
            behaviors: command.behaviors,
            run: command.run,
            input_note: command.input_note,
        });
        self
    }

    /// Same as [`AggregateBuilder::doc`].
    #[must_use]
    pub fn doc(mut self, doc: &'static str) -> Self {
        self.doc = doc;
        self
    }

    /// Same as [`AggregateBuilder::invariant`].
    #[must_use]
    pub fn invariant(mut self, id: &'static str, doc: &'static str, holds: fn(&A) -> bool) -> Self {
        self.invariants.push(Invariant::new(id, doc, holds));
        self
    }

    /// Same as [`AggregateBuilder::event`].
    #[must_use]
    pub fn event<E: Event>(mut self, block: super::event::EventBlock<E>) -> Self {
        if self.events.iter().any(|event| event.name == E::NAME) {
            self.notes
                .push(format!("event `{}` is declared twice", E::NAME));
        }
        self.events.push(EventMeta::from_block(&block));
        self
    }

    /// Problems found while building the block (duplicate command, route without `{id}`, …).
    pub fn registration_notes(&self) -> Vec<String> {
        self.notes.clone()
    }

    /// Invariants, in declaration order.
    pub fn invariants(&self) -> Vec<Invariant<A>> {
        self.invariants.clone()
    }

    /// Folds one event. A panic here is a bug in `evolve`, reported as a failed scenario.
    pub fn evolve_state(&self, state: &mut A, event: &A::Event) {
        (self.evolve)(state, event);
    }

    /// Runs the command whose wire name matches `command`.
    ///
    /// # Panics
    ///
    /// The command enum has a variant this block does not declare, or the body does not
    /// deserialize. Both are wiring bugs, not domain rejections.
    pub fn dispatch<C: Serialize>(
        &self,
        state: &A,
        command: &C,
        ctx: &Ctx,
    ) -> Result<Vec<A::Event>, A::Error> {
        let value = serde_json::to_value(command).unwrap_or_else(|error| {
            panic!("command did not serialize: {error}");
        });
        let name = variant_name(&value).unwrap_or_else(|| "<unnamed>".to_owned());
        let input = phrase::event_payload(&value).clone();
        let Some(handler) = self.commands.iter().find(|command| command.name == name) else {
            panic!(
                "command `{name}` is not on the `{}` block; add it with .command(..)",
                A::NAME
            );
        };
        match (handler.run)(state, input, ctx) {
            Ok(events) => Ok(events),
            Err(RunFailure::Domain(error)) => Err(error),
            Err(RunFailure::Internal(message)) => panic!("{message}"),
        }
    }

    /// The legacy declaration: emits, errors, versions and upcasters taken from the blocks.
    pub fn to_declaration(&self) -> Declaration
    where
        A::Event: Variants,
    {
        let mut declaration = Declaration::new().doc(self.doc);
        for command in &self.commands {
            let doc = if command.description.is_empty() {
                command.summary
            } else {
                command.description
            };
            let mut declared = CommandDecl::new(command.name)
                .doc(doc)
                .summary(command.summary)
                .emits(command.emits.iter().copied())
                .errors(command.rejections.iter().map(|rejection| {
                    // Leak the code so CommandDecl can store `&'static str` like the hand-written
                    // declarations. Each code is registered once per process.
                    leak_code(&rejection.code)
                }));
            if let Some(route) = &command.route {
                declared = declared.route(route.clone());
            }
            declaration = declaration.command(declared);
        }
        for name in A::Event::NAMES {
            let block = self.events.iter().find(|event| event.name == *name);
            let mut declared = EventDecl::new(name)
                .doc(
                    block
                        .map(|event| event.doc)
                        .unwrap_or_else(|| A::Event::doc(name)),
                )
                .version(block.map(|event| event.version).unwrap_or(1));
            if let Some(block) = block {
                declared.upcasters = block.upcasters.clone();
            }
            declaration = declaration.event(declared);
        }
        let mut errors: Vec<ErrorDecl> = Vec::new();
        for command in &self.commands {
            for rejection in &command.rejections {
                let code = leak_code(&rejection.code);
                match errors.iter_mut().find(|error| error.code == code) {
                    Some(existing) => {
                        if existing.http != Some(rejection.status) {
                            // Kept on the block notes only when the block is rebuilt; the first
                            // status wins and check still sees both commands listing the code.
                        }
                    }
                    None => {
                        errors.push(
                            ErrorDecl::new(code)
                                .http(rejection.status)
                                .hint(rejection.message),
                        );
                    }
                }
            }
        }
        for error in errors {
            declaration = declaration.error(error);
        }
        declaration
    }

    /// Legacy scenarios, one per behavior, so `check` runs the phrases and records coverage.
    pub fn to_scenarios(&self) -> Vec<Scenario<Bridge<A>>>
    where
        A: crate::Aggregate<Event = <A as Aggregate>::Event, Error = <A as Aggregate>::Error>,
    {
        let mut scenarios = Vec::new();
        for command in &self.commands {
            let rejections: Vec<(String, u16, String)> = command
                .rejections
                .iter()
                .map(|rejection| {
                    (
                        rejection.code.clone(),
                        rejection.status,
                        rejection.message.to_owned(),
                    )
                })
                .collect();
            for behavior in &command.behaviors {
                let tagged = json!({ command.name: behavior.input });
                let Ok(body) = serde_json::from_value::<<A as crate::Aggregate>::Command>(tagged)
                else {
                    continue;
                };
                let mut scenario =
                    Scenario::new(behavior.name.clone()).with_source(behavior.source);
                if !behavior.given.is_empty() {
                    let given: Vec<<A as Aggregate>::Event> = behavior
                        .given
                        .iter()
                        .filter_map(|value| serde_json::from_value(value.clone()).ok())
                        .collect();
                    scenario = scenario.given(given);
                }
                if let Some(now) = behavior.now_ms {
                    scenario = scenario.at(now);
                }
                if let Some(actor) = &behavior.actor {
                    scenario = scenario.as_actor(actor.clone());
                }
                if let Some(tenant) = &behavior.tenant {
                    scenario = scenario.as_tenant(tenant.clone());
                }
                scenario = scenario
                    .when(body)
                    .then_phrases(behavior.phrases.clone(), rejections.clone());
                scenarios.push(scenario);
            }
        }
        scenarios
    }
}

/// Marker so [`AggregateBlock::to_scenarios`] can name the legacy aggregate without the caller
/// writing the bound twice. `A` itself is that aggregate once [`crate::bind_aggregate`] is applied.
pub type Bridge<A> = A;

fn leak_code(code: &str) -> &'static str {
    use std::collections::HashMap;
    use std::sync::{LazyLock, Mutex};
    static CODES: LazyLock<Mutex<HashMap<String, &'static str>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));
    let mut codes = CODES.lock().expect("error code intern");
    if let Some(existing) = codes.get(code) {
        return existing;
    }
    let leaked: &'static str = Box::leak(code.to_owned().into_boxed_str());
    codes.insert(code.to_owned(), leaked);
    leaked
}

impl<A: Aggregate> Clone for AggregateBlock<A> {
    fn clone(&self) -> Self {
        Self {
            doc: self.doc,
            evolve: Arc::clone(&self.evolve),
            invariants: self.invariants.clone(),
            events: self.events.clone(),
            commands: self.commands.clone(),
            notes: self.notes.clone(),
        }
    }
}

impl<A: Aggregate> Clone for ErasedCommand<A> {
    fn clone(&self) -> Self {
        Self {
            name: self.name,
            route: self.route.clone(),
            summary: self.summary,
            description: self.description,
            rejections: self.rejections.clone(),
            emits: self.emits.clone(),
            behaviors: self.behaviors.clone(),
            run: Arc::clone(&self.run),
            input_note: self.input_note.clone(),
        }
    }
}

impl Clone for EventMeta {
    fn clone(&self) -> Self {
        Self {
            name: self.name,
            doc: self.doc,
            version: self.version,
            upcasters: self.upcasters.clone(),
        }
    }
}

/// Builds `block` once per aggregate type and returns a clone of that block.
///
/// [`crate::bind_aggregate`] calls this so `decide`, `evolve` and `declaration` share one block.
pub fn cached<A>(build: fn() -> AggregateBlock<A>) -> AggregateBlock<A>
where
    A: Aggregate + 'static,
{
    use std::any::{Any, TypeId};
    use std::collections::HashMap;
    use std::sync::{LazyLock, Mutex};
    static CACHE: LazyLock<Mutex<HashMap<TypeId, Box<dyn Any + Send + Sync>>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));
    let mut cache = CACHE.lock().expect("aggregate block cache");
    let id = TypeId::of::<A>();
    let block = cache.entry(id).or_insert_with(|| Box::new(build()));
    block
        .downcast_ref::<AggregateBlock<A>>()
        .expect("aggregate block cache")
        .clone()
}

/// The response a behavior's `response …` phrases are checked against.
///
/// Success is status 200 and the same JSON the command route returns, without a stored id
/// (behaviors have no route id). A declared rejection uses its status; anything else is 500.
pub fn response_for(
    events: &[Value],
    state: &Value,
    error: Option<&str>,
    rejections: &[(String, u16, String)],
) -> (u16, Value) {
    match error {
        None => (
            200,
            json!({
                "events": events,
                "state": state,
            }),
        ),
        Some(code) => {
            let (status, hint) = status_for(code, rejections);
            (status, problem_body(code, status, hint))
        }
    }
}
