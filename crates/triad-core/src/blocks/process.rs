//! A process block: react to an event by sending commands.

use std::sync::Arc;

use serde::Serialize;
use serde_json::Value;

use super::command::command_name;
use super::event::Event;
use super::phrase::{self, event_name};
use crate::scenario::ScenarioResult;

/// A command a process wants the caller to run.
#[derive(Clone, Debug, PartialEq)]
pub struct CommandIntent {
    /// Aggregate name.
    pub aggregate: &'static str,
    /// Target stream.
    pub id: String,
    /// Command JSON, externally tagged (`{"FlagForReview": {..}}`).
    pub command: Value,
}

impl CommandIntent {
    /// Wire name of [`command`](Self::command).
    pub fn command_name(&self) -> String {
        event_name(&self.command).unwrap_or("").to_owned()
    }
}

/// What an `.on` closure may do: read the stream id and send a command.
pub struct ReactCtx<'a> {
    stream_id: &'a str,
}

impl<'a> ReactCtx<'a> {
    /// The stream that emitted the event.
    #[must_use]
    pub fn stream_id(&self) -> &'a str {
        self.stream_id
    }

    /// Sends `command` to aggregate `A`. The command is chosen by the input type, so two
    /// commands cannot share one body type.
    #[must_use]
    pub fn send<A, C>(&self, id: impl Into<String>, command: C) -> CommandIntent
    where
        A: super::Aggregate,
        C: Serialize + 'static,
    {
        let name = command_name::<C>().unwrap_or("Unregistered");
        let body = serde_json::to_value(&command).unwrap_or(Value::Null);
        CommandIntent {
            aggregate: A::NAME,
            id: id.into(),
            command: serde_json::json!({ name: body }),
        }
    }
}

struct Reaction {
    aggregate: &'static str,
    event: &'static str,
    #[allow(clippy::type_complexity)]
    react: Arc<dyn Fn(&Value, &str) -> Vec<CommandIntent> + Send + Sync>,
}

/// A process: one event in, zero or more commands out.
pub struct Process {
    name: &'static str,
    doc: &'static str,
    reactions: Vec<Reaction>,
    behaviors: Vec<ProcessBehavior>,
}

impl Clone for Process {
    fn clone(&self) -> Self {
        Self {
            name: self.name,
            doc: self.doc,
            reactions: self
                .reactions
                .iter()
                .map(|reaction| Reaction {
                    aggregate: reaction.aggregate,
                    event: reaction.event,
                    react: Arc::clone(&reaction.react),
                })
                .collect(),
            behaviors: self.behaviors.clone(),
        }
    }
}

impl std::fmt::Debug for Process {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Process")
            .field("name", &self.name)
            .finish()
    }
}

/// A process named `name` (camelCase is fine: `overdraftReview`). It is not a catalog join key.
pub fn process(name: &'static str) -> Process {
    Process {
        name,
        doc: "",
        reactions: Vec::new(),
        behaviors: Vec::new(),
    }
}

impl Process {
    /// Catalog explanation.
    #[must_use]
    pub fn doc(mut self, doc: &'static str) -> Self {
        self.doc = doc;
        self
    }

    /// Reacts to one event. Return the commands to send; an empty list sends nothing.
    #[must_use]
    pub fn on<E, F>(mut self, react: F) -> Self
    where
        E: Event,
        F: Fn(&E, &ReactCtx<'_>) -> Vec<CommandIntent> + Send + Sync + 'static,
    {
        self.reactions.push(Reaction {
            aggregate: E::AGGREGATE,
            event: E::NAME,
            react: Arc::new(move |payload, stream| {
                let Ok(event) = serde_json::from_value::<E>(payload.clone()) else {
                    return Vec::new();
                };
                let ctx = ReactCtx { stream_id: stream };
                react(&event, &ctx)
            }),
        });
        self
    }

    /// Scenarios. [`ProcessDraft::when_event`] is the event; phrases are `sends …`.
    #[must_use]
    pub fn behaviors<F>(mut self, build: F) -> Self
    where
        F: Fn(&dyn Fn(&str) -> ProcessDraft) -> Vec<ProcessBehavior>,
    {
        let start = |name: &str| ProcessDraft::new(name);
        self.behaviors = build(&start);
        self
    }

    /// Catalog name.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Explanation.
    #[must_use]
    pub fn doc_text(&self) -> &'static str {
        self.doc
    }

    /// Commands to send because this stored event happened. Empty when no reaction matches.
    #[must_use]
    pub fn react(&self, aggregate: &str, stream_id: &str, payload: &Value) -> Vec<CommandIntent> {
        let event = event_name(payload).unwrap_or("");
        let inner = phrase::event_payload(payload);
        self.reactions
            .iter()
            .filter(|reaction| reaction.aggregate == aggregate && reaction.event == event)
            .flat_map(|reaction| (reaction.react)(inner, stream_id))
            .collect()
    }

    pub(crate) fn run_scenarios(&self, runner: &str) -> Vec<ScenarioResult> {
        if self.behaviors.is_empty() {
            return vec![ScenarioResult::panicked(
                self.name,
                "<process>",
                "",
                "process has no behaviors",
                runner,
            )];
        }
        self.behaviors
            .iter()
            .map(|behavior| {
                let sent = self.react(&behavior.aggregate, &behavior.stream_id, &behavior.payload);
                let described: Vec<(String, String, String)> = sent
                    .iter()
                    .map(|intent| {
                        (
                            intent.command_name(),
                            intent.aggregate.to_owned(),
                            intent.id.clone(),
                        )
                    })
                    .collect();
                let failures = phrase::check_sends(&behavior.phrases, &described);
                ScenarioResult {
                    aggregate: self.name.to_owned(),
                    scenario: behavior.name.clone(),
                    source: String::new(),
                    commands: described
                        .iter()
                        .map(|(command, aggregate, id)| format!("{aggregate}.{command}@{id}"))
                        .collect(),
                    passed: failures.is_empty(),
                    failures,
                    emitted_events: Vec::new(),
                    errors_observed: Vec::new(),
                    command_errors: Vec::new(),
                    command_emits: Vec::new(),
                    failed_step: None,
                    context: None,
                }
            })
            .collect()
    }

    pub(crate) fn scenario_names(&self) -> Vec<String> {
        self.behaviors
            .iter()
            .map(|behavior| behavior.name.clone())
            .collect()
    }
}

/// A process scenario before the event.
pub struct ProcessDraft {
    name: String,
}

/// A process scenario collecting `sends` phrases.
#[derive(Clone)]
pub struct ProcessBehavior {
    name: String,
    aggregate: String,
    stream_id: String,
    payload: Value,
    phrases: Vec<String>,
}

impl ProcessDraft {
    fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
        }
    }

    /// The event that just happened on `stream`.
    #[must_use]
    pub fn when_event<E: Event + Serialize>(
        self,
        stream: impl Into<String>,
        event: E,
    ) -> ProcessBehavior {
        let payload = serde_json::to_value(&event).unwrap_or(Value::Null);
        ProcessBehavior {
            name: self.name,
            aggregate: E::AGGREGATE.to_owned(),
            stream_id: stream.into(),
            payload: serde_json::json!({ E::NAME: payload }),
            phrases: Vec::new(),
        }
    }
}

impl ProcessBehavior {
    /// The first phrase (`sends FlagForReview to Account acc-1` or `sends no commands`).
    #[must_use]
    pub fn then(mut self, phrase: impl Into<String>) -> Self {
        self.phrases.push(phrase.into());
        self
    }

    /// Another phrase.
    #[must_use]
    pub fn and(self, phrase: impl Into<String>) -> Self {
        self.then(phrase)
    }
}

/// Catalog row for a process. Omitted from the model hash when an app has none.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProcessModel {
    /// Name.
    pub name: String,
    /// Explanation.
    pub doc: String,
    /// Scenario names.
    pub scenarios: Vec<String>,
}

impl Process {
    pub(crate) fn model(&self) -> ProcessModel {
        ProcessModel {
            name: self.name.to_owned(),
            doc: self.doc.to_owned(),
            scenarios: self.scenario_names(),
        }
    }
}
