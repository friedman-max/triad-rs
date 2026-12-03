//! my-app: a triad-rs domain model.
//!
//! The model is plain Rust: state, commands, events and errors; two pure functions (`decide`
//! and `evolve`); a declaration; and scenarios. `cargo triad check --strict` runs them all.
//! Start by reading `Task` below, then change it to your domain (see AGENTS.md).

use thiserror::Error;
use triad_core::prelude::*;

/// Lifecycle of a task.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Status {
    /// Not created yet (initial state).
    #[default]
    New,
    /// Created and not done.
    Open,
    /// Completed.
    Done,
}

/// A to-do task.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Task {
    /// Lifecycle status.
    pub status: Status,
    /// What needs doing.
    pub title: String,
    /// When it was completed (ms since the Unix epoch), if it is done.
    pub completed_at_ms: Option<i64>,
}

/// Commands accepted by [`Task`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub enum TaskCommand {
    /// Create the task.
    Create {
        /// What needs doing (1 to 200 characters).
        title: String,
    },
    /// Mark the task done.
    Complete,
    /// Mark a done task as not done again.
    Reopen,
}

/// Events emitted by [`Task`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub enum TaskEvent {
    /// The task was created.
    Created {
        /// What needs doing.
        title: String,
    },
    /// The task was completed.
    Completed {
        /// Completion time (ms since the Unix epoch), taken from the command context.
        at_ms: i64,
    },
    /// The task was reopened.
    Reopened,
}

/// Domain errors for [`Task`].
#[derive(Clone, Debug, PartialEq, Eq, Error, Serialize, JsonSchema)]
pub enum TaskError {
    /// `Create` on a task that exists.
    #[error("task already exists")]
    AlreadyExists,
    /// `Complete` before `Create`.
    #[error("task has not been created")]
    NotCreated,
    /// The title is empty or longer than 200 characters.
    #[error("title must be 1 to 200 characters")]
    InvalidTitle,
    /// `Complete` on a done task.
    #[error("task is already done")]
    AlreadyDone,
    /// `Reopen` on a task that is not done.
    #[error("task is not done")]
    NotDone,
}

impl DomainError for TaskError {
    fn code(&self) -> &'static str {
        match self {
            Self::AlreadyExists => "task.already_exists",
            Self::NotCreated => "task.not_created",
            Self::InvalidTitle => "task.invalid_title",
            Self::AlreadyDone => "task.already_done",
            Self::NotDone => "task.not_done",
        }
    }
}

impl Aggregate for Task {
    const NAME: &'static str = "Task";
    type Id = String;
    type Command = TaskCommand;
    type Event = TaskEvent;
    type Error = TaskError;

    fn initial() -> Self {
        Self::default()
    }

    /// Pure: decides from the current state, the command and the context (time, actor).
    fn decide(&self, command: &TaskCommand, ctx: &Ctx) -> Result<Vec<TaskEvent>, TaskError> {
        match (self.status, command) {
            (Status::New, TaskCommand::Create { title }) => {
                let length = title.trim().chars().count();
                if length == 0 || length > 200 {
                    return Err(TaskError::InvalidTitle);
                }
                Ok(vec![TaskEvent::Created {
                    title: title.trim().to_owned(),
                }])
            }
            (_, TaskCommand::Create { .. }) => Err(TaskError::AlreadyExists),
            (Status::New, TaskCommand::Complete) => Err(TaskError::NotCreated),
            (Status::Open, TaskCommand::Complete) => {
                Ok(vec![TaskEvent::Completed { at_ms: ctx.now_ms }])
            }
            (Status::Done, TaskCommand::Complete) => Err(TaskError::AlreadyDone),
            (Status::New, TaskCommand::Reopen) => Err(TaskError::NotCreated),
            (Status::Open, TaskCommand::Reopen) => Err(TaskError::NotDone),
            (Status::Done, TaskCommand::Reopen) => Ok(vec![TaskEvent::Reopened]),
        }
    }

    /// Total: applies one event to the state. Never fails.
    fn evolve(&mut self, event: &TaskEvent) {
        match event {
            TaskEvent::Created { title } => {
                self.status = Status::Open;
                self.title.clone_from(title);
            }
            TaskEvent::Completed { at_ms } => {
                self.status = Status::Done;
                self.completed_at_ms = Some(*at_ms);
            }
            TaskEvent::Reopened => {
                self.status = Status::Open;
                self.completed_at_ms = None;
            }
        }
    }

    /// What the model promises: each command's events and errors, with HTTP status and hints.
    fn declaration() -> Declaration {
        Declaration::new()
            .doc("A to-do task that can be completed.")
            .command(
                CommandDecl::new("Create")
                    .doc("Create the task with a title.")
                    .emits(["Created"])
                    .errors(["task.already_exists", "task.invalid_title"]),
            )
            .command(
                CommandDecl::new("Complete")
                    .doc("Mark the task done.")
                    .emits(["Completed"])
                    .errors(["task.not_created", "task.already_done"]),
            )
            .command(
                CommandDecl::new("Reopen")
                    .doc("Mark a done task as not done.")
                    .emits(["Reopened"])
                    .errors(["task.not_created", "task.not_done"]),
            )
            .event(EventDecl::new("Created").doc("The task was created."))
            .event(EventDecl::new("Completed").doc("The task was completed."))
            .event(EventDecl::new("Reopened").doc("The task was reopened."))
            .error(
                ErrorDecl::new("task.already_exists")
                    .http(409)
                    .hint("Use a new id."),
            )
            .error(
                ErrorDecl::new("task.not_created")
                    .http(404)
                    .hint("Send Create first."),
            )
            .error(
                ErrorDecl::new("task.invalid_title")
                    .http(422)
                    .hint("Send a title of 1 to 200 characters."),
            )
            .error(ErrorDecl::new("task.already_done").http(409))
            .error(ErrorDecl::new("task.not_done").http(409))
    }

    /// Rules that must hold after every event.
    fn invariants() -> Vec<Invariant<Self>> {
        vec![Invariant::new(
            "done_has_completion_time",
            "A task is done exactly when it has a completion time.",
            |t| (t.status == Status::Done) == t.completed_at_ms.is_some(),
        )]
    }
}

fn created(title: &str) -> TaskEvent {
    TaskEvent::Created {
        title: title.into(),
    }
}

impl Spec for Task {
    /// Given / when / then examples. They are the tests and the documentation.
    fn scenarios() -> Vec<Scenario<Self>> {
        use TaskCommand as C;
        use TaskEvent as E;
        vec![
            Self::scenario("Create a task")
                .when(C::Create {
                    title: "  Buy milk ".into(),
                })
                .then_events([created("Buy milk")])
                .then_state("the title is trimmed", |t| t.title == "Buy milk"),
            Self::scenario("A blank title is rejected")
                .when(C::Create {
                    title: "   ".into(),
                })
                .then_error("task.invalid_title"),
            Self::scenario("Creating an existing task is rejected")
                .given([created("Buy milk")])
                .when(C::Create {
                    title: "Again".into(),
                })
                .then_error("task.already_exists"),
            Self::scenario("Complete records when it happened")
                .given([created("Buy milk")])
                .at(1_700_000_000_000)
                .when(C::Complete)
                .then_events([E::Completed {
                    at_ms: 1_700_000_000_000,
                }])
                .then_state("done with a time", |t| {
                    t.status == Status::Done && t.completed_at_ms == Some(1_700_000_000_000)
                }),
            Self::scenario("Completing twice is rejected")
                .given([created("Buy milk"), E::Completed { at_ms: 1 }])
                .when(C::Complete)
                .then_error("task.already_done"),
            Self::scenario("Completing a task that was never created is rejected")
                .when(C::Complete)
                .then_error("task.not_created"),
            Self::scenario("Reopen a done task")
                .given([created("Buy milk"), E::Completed { at_ms: 1 }])
                .when(C::Reopen)
                .then_events([E::Reopened])
                .then_state("open again, no completion time", |t| {
                    t.status == Status::Open && t.completed_at_ms.is_none()
                }),
            Self::scenario("Reopening an open task is rejected")
                .given([created("Buy milk")])
                .when(C::Reopen)
                .then_error("task.not_done"),
            Self::scenario("Reopening a task that was never created is rejected")
                .when(C::Reopen)
                .then_error("task.not_created"),
        ]
    }
}

/// Everything registered in this application. The persistence choice lives here, not in the
/// domain types: `StateStored` keeps one row per task, `EventSourced` keeps the event history.
pub fn app() -> App {
    App::new("my-app")
        .runner("cargo triad")
        .aggregate::<Task>(Persistence::StateStored)
}
