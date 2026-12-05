//! `execute` learns the command's variant name once. A second `variant_name` would serialize again.

use std::sync::atomic::{AtomicUsize, Ordering};

use serde::ser::{Serialize, Serializer};
use triad_core::prelude::*;
use triad_runtime::{MemoryStore, Runtime};

static SERIALIZES: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
struct Once;

#[derive(Clone, Debug, PartialEq, Deserialize, JsonSchema)]
enum OnceCommand {
    Ping,
}

impl Serialize for OnceCommand {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        SERIALIZES.fetch_add(1, Ordering::SeqCst);
        serializer.serialize_str("Ping")
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
enum OnceEvent {
    Pong,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error, Serialize, JsonSchema)]
enum OnceError {}

impl DomainError for OnceError {
    fn code(&self) -> &'static str {
        match *self {}
    }
}

impl Aggregate for Once {
    const NAME: &'static str = "Once";
    type Id = String;
    type Command = OnceCommand;
    type Event = OnceEvent;
    type Error = OnceError;

    fn initial() -> Self {
        Self
    }

    fn decide(&self, _: &OnceCommand, _: &Ctx) -> Result<Vec<OnceEvent>, OnceError> {
        Ok(Vec::new())
    }

    fn evolve(&mut self, _: &OnceEvent) {}

    fn declaration() -> Declaration {
        Declaration::new()
            .command(CommandDecl::new("Ping"))
            .event(EventDecl::new("Pong"))
    }
}

impl Spec for Once {
    fn scenarios() -> Vec<Scenario<Self>> {
        Vec::new()
    }
}

#[tokio::test]
async fn the_command_name_is_serialized_once() {
    SERIALIZES.store(0, Ordering::SeqCst);
    let runtime = Runtime::new(
        &App::new("once").aggregate::<Once>(Persistence::EventSourced),
        MemoryStore::new(),
    );
    runtime
        .execute::<Once>(&"o".to_owned(), &OnceCommand::Ping, &Ctx::new(0))
        .await
        .unwrap();
    assert_eq!(
        SERIALIZES.load(Ordering::SeqCst),
        1,
        "variant_name must run once per command"
    );
}
