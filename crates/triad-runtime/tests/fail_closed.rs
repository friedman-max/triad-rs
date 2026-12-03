//! The runtime refuses to save behaviour the declaration does not allow, and invariant breaks.

use triad_core::prelude::*;
use triad_runtime::{ExecError, MemoryStore, Runtime, Store};

/// A deliberately buggy aggregate: `Bump` emits `Bumped` but declares nothing; `Fail` returns
/// an undeclared error; `Break` pushes the counter past its invariant.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
struct Rogue {
    count: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
enum RogueCommand {
    Bump,
    Fail,
    Break,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
enum RogueEvent {
    Bumped,
    Broke,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error, Serialize, JsonSchema)]
enum RogueError {
    #[error("nope")]
    Nope,
}

impl DomainError for RogueError {
    fn code(&self) -> &'static str {
        "rogue.nope"
    }
}

impl Aggregate for Rogue {
    const NAME: &'static str = "Rogue";
    type Id = String;
    type Command = RogueCommand;
    type Event = RogueEvent;
    type Error = RogueError;

    fn initial() -> Self {
        Self::default()
    }

    fn decide(&self, command: &RogueCommand, _ctx: &Ctx) -> Result<Vec<RogueEvent>, RogueError> {
        match command {
            RogueCommand::Bump => Ok(vec![RogueEvent::Bumped]),
            RogueCommand::Fail => Err(RogueError::Nope),
            RogueCommand::Break => Ok(vec![RogueEvent::Broke]),
        }
    }

    fn evolve(&mut self, event: &RogueEvent) {
        match event {
            RogueEvent::Bumped => self.count = self.count.saturating_add(1),
            RogueEvent::Broke => self.count = 100,
        }
    }

    fn declaration() -> Declaration {
        Declaration::new()
            .command(CommandDecl::new("Bump")) // emits nothing declared
            .command(CommandDecl::new("Fail")) // errors nothing declared
            .command(CommandDecl::new("Break").emits(["Broke"]))
            .event(EventDecl::new("Bumped"))
            .event(EventDecl::new("Broke"))
            .error(ErrorDecl::new("rogue.nope"))
    }

    fn invariants() -> Vec<Invariant<Self>> {
        vec![Invariant::new("small", "count stays below 10", |s| {
            s.count < 10
        })]
    }
}

impl Spec for Rogue {
    fn scenarios() -> Vec<Scenario<Self>> {
        vec![]
    }
}

fn runtime() -> Runtime<MemoryStore> {
    Runtime::new(
        &App::new("rogue").aggregate::<Rogue>(Persistence::EventSourced),
        MemoryStore::new(),
    )
}

#[tokio::test]
async fn undeclared_events_errors_and_invariant_breaks_save_nothing() {
    let rt = runtime();
    let id = "r1".to_string();
    let ctx = Ctx::new(0);

    let err = rt
        .execute::<Rogue>(&id, &RogueCommand::Bump, &ctx)
        .await
        .unwrap_err();
    assert!(matches!(err, ExecError::UndeclaredBehaviour(_)), "{err:?}");
    assert_eq!(err.code(), "triad.undeclared_behaviour");

    let err = rt
        .execute::<Rogue>(&id, &RogueCommand::Fail, &ctx)
        .await
        .unwrap_err();
    assert!(matches!(err, ExecError::UndeclaredBehaviour(_)), "{err:?}");

    let err = rt
        .execute::<Rogue>(&id, &RogueCommand::Break, &ctx)
        .await
        .unwrap_err();
    assert!(
        matches!(err, ExecError::InvariantViolated("small")),
        "{err:?}"
    );
    assert_eq!(err.code(), "triad.invariant_violated");

    assert!(
        rt.store()
            .load_events("Rogue", "r1")
            .await
            .unwrap()
            .is_empty()
    );
    assert!(rt.store().pending_outbox(10).await.unwrap().is_empty());
}
