//! A command that emits no events changes nothing, whatever the persistence.

use triad_core::prelude::*;
use triad_runtime::{MemoryStore, Runtime, Store};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
struct Quiet {
    seen: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
enum QuietCommand {
    Nothing,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
enum QuietEvent {
    Seen,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error, Serialize, JsonSchema)]
enum QuietError {}

impl DomainError for QuietError {
    fn code(&self) -> &'static str {
        match *self {}
    }
}

impl Aggregate for Quiet {
    const NAME: &'static str = "Quiet";
    type Id = String;
    type Command = QuietCommand;
    type Event = QuietEvent;
    type Error = QuietError;

    fn initial() -> Self {
        Self::default()
    }

    fn decide(&self, _command: &QuietCommand, _ctx: &Ctx) -> Result<Vec<QuietEvent>, QuietError> {
        Ok(vec![])
    }

    fn evolve(&mut self, _event: &QuietEvent) {
        self.seen = true;
    }

    fn declaration() -> Declaration {
        Declaration::new()
            .command(CommandDecl::new("Nothing"))
            .event(EventDecl::new("Seen"))
    }
}

impl Spec for Quiet {
    fn scenarios() -> Vec<Scenario<Self>> {
        vec![]
    }
}

#[tokio::test]
async fn no_events_writes_nothing_for_either_persistence() {
    for persistence in [Persistence::EventSourced, Persistence::StateStored] {
        let rt = Runtime::new(
            &App::new("quiet").aggregate::<Quiet>(persistence),
            MemoryStore::new(),
        );
        let id = "q1".to_string();
        let done = rt
            .execute::<Quiet>(&id, &QuietCommand::Nothing, &Ctx::new(0))
            .await
            .unwrap();
        assert_eq!(done.version, 0, "{persistence:?}");
        assert_eq!(rt.load::<Quiet>(&id).await.unwrap().version, 0);
        assert!(rt.store().load_state("Quiet", &id).await.unwrap().is_none());
    }
}
