//! Block builders: phrases, routes, an upcaster and a process.

use std::num::NonZeroU64;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_core::blocks::{Aggregate as BlockAggregate, aggregate, command, event, process};
use triad_core::prelude::*;
use triad_core::{CheckOptions, check};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
struct Jar {
    open: bool,
    cents: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
struct Open {
    owner: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
struct Add {
    cents: NonZeroU64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
struct Opened {
    owner: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
struct Added {
    cents: NonZeroU64,
}

triad_core::events! {
    enum JarEvent for Jar {
        Opened,
        Added,
    }
}

triad_core::commands! {
    enum JarCommand for Jar {
        Open,
        Add,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
enum JarError {
    Closed,
}

impl std::fmt::Display for JarError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("jar is closed")
    }
}

impl std::error::Error for JarError {}

impl DomainError for JarError {
    fn code(&self) -> &'static str {
        "jar.closed"
    }
}

impl BlockAggregate for Jar {
    const NAME: &'static str = "Jar";
    type Id = String;
    type Event = JarEvent;
    type Error = JarError;

    fn initial() -> Self {
        Self::default()
    }
}

fn open_jar() -> triad_core::blocks::Command<Jar, Open> {
    command::<Jar>("Open")
        .post("/jars/{id}/open")
        .summary("Open the jar")
        .input::<Open>()
        .emits::<Opened>()
        .decide(|_jar, input| {
            Ok(Opened {
                owner: input.owner.clone(),
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("opens")
                    .when(Open {
                        owner: "ada".into(),
                    })
                    .then("command emits Opened")
                    .and("state has open true")
                    .and("response status is 200"),
            ]
        })
}

fn add() -> triad_core::blocks::Command<Jar, Add> {
    command::<Jar>("Add")
        .post("/jars/{id}/add")
        .summary("Add cents")
        .input::<Add>()
        .emits::<Added>()
        .rejects(JarError::Closed, 409, "Open the jar first")
        .decide(|jar, input| {
            if !jar.open {
                return Err(JarError::Closed);
            }
            Ok(Added { cents: input.cents })
        })
        .behaviors(|scenario| {
            vec![
                scenario("adds")
                    .given_events([JarEvent::from(Opened {
                        owner: "ada".into(),
                    })])
                    .when(Add {
                        cents: NonZeroU64::new(5).unwrap(),
                    })
                    .then("command emits Added")
                    .and("event has cents 5")
                    .and("state has cents 5")
                    .and("response status is 200"),
                scenario("closed")
                    .when(Add {
                        cents: NonZeroU64::new(1).unwrap(),
                    })
                    .then("command is rejected with closed")
                    .and("response status is 409")
                    .and(r#"response body has code "jar.closed""#),
            ]
        })
}

fn jar() -> triad_core::blocks::AggregateBlock<Jar> {
    aggregate::<Jar>()
        .doc("A jar of cents.")
        .evolve(|jar, event| match event {
            JarEvent::Opened(_) => jar.open = true,
            JarEvent::Added(added) => {
                jar.cents = jar
                    .cents
                    .saturating_add(i64::try_from(added.cents.get()).unwrap_or(i64::MAX));
            }
        })
        .event(
            event::<Added>()
                .doc("Cents were added.")
                .version(2)
                .upcast_from(1, |old| {
                    let cents = old
                        .get("Added")
                        .and_then(|payload| payload.get("n"))
                        .cloned()
                        .unwrap_or(serde_json::json!(0));
                    Ok(serde_json::json!({ "Added": { "cents": cents } }))
                }),
        )
        .command(open_jar())
        .command(add())
}

triad_core::bind_aggregate!(Jar, JarCommand, jar);

fn watch() -> triad_core::blocks::Process {
    process("watchJar")
        .doc("Notes a large addition.")
        .on::<Added, _>(|_event, ctx| {
            vec![ctx.send::<Jar, Open>(
                ctx.stream_id(),
                Open {
                    owner: "review".into(),
                },
            )]
        })
        .behaviors(|scenario| {
            vec![
                scenario("an add notifies")
                    .when_event(
                        "jar-1",
                        Added {
                            cents: NonZeroU64::new(11).unwrap(),
                        },
                    )
                    .then("sends Open to Jar jar-1"),
            ]
        })
}

fn app() -> App {
    let _ = jar();
    App::new("jars")
        .aggregate::<Jar>(Persistence::EventSourced)
        .process(watch())
}

#[test]
fn block_scenarios_pass_and_publish_the_route() {
    let application = app();
    let report = check(&application, CheckOptions::strict());
    assert!(report.passed, "{:#?}", report.violations);
    let catalog = application.catalog();
    let model = catalog.aggregate("Jar").unwrap();
    assert_eq!(
        model
            .commands
            .iter()
            .find(|command| command.name == "Add")
            .unwrap()
            .route
            .as_deref(),
        Some("/jars/{id}/add")
    );
    assert_eq!(
        model
            .events
            .iter()
            .find(|event| event.name == "Added")
            .unwrap()
            .version,
        2
    );
    assert_eq!(catalog.processes[0].name, "watchJar");
}

#[test]
fn phrase_table_is_the_documented_one() {
    let table = triad_core::blocks::PHRASES;
    for phrase in [
        "command emits <Event>",
        "command is rejected with <code>",
        "event has <path> <value>",
        "state has <path> <value>",
        "response status is <N>",
        "response body has <path> <value>",
        "response body is empty",
        "sends <Input> to <Aggregate> <id>",
        "sends no commands",
    ] {
        assert!(table.contains(phrase), "{phrase}");
    }
}
