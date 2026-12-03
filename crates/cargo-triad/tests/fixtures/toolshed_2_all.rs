//! toolshed: a neighbourhood tool library. Members borrow tools for up to two weeks.
//!
//! Written from `docs/domain/*.md` (the output of discovery); see docs/discovery.md.

use thiserror::Error;
use triad_core::prelude::*;

const DAY_MS: i64 = 86_400_000;
/// The longest loan, in days (a rule from the glossary: "a loan is at most 14 days").
const MAX_LOAN_DAYS: u32 = 14;

/// Where a tool is in its life.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Status {
    /// Not registered yet (initial state).
    #[default]
    New,
    /// On the shelf.
    Available,
    /// Lent to a member.
    OnLoan,
}

/// A tool the library owns.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Tool {
    /// Where the tool is in its life.
    pub status: Status,
    /// What the tool is called.
    pub name: String,
    /// Who has it, while it is on loan.
    pub borrower: Option<String>,
    /// When it is due back (ms since the Unix epoch), while it is on loan.
    pub due_at_ms: Option<i64>,
}

/// Commands accepted by [`Tool`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub enum ToolCommand {
    /// Add a tool to the library.
    Register {
        /// What the tool is called (1 to 80 characters).
        name: String,
    },
    /// Lend the tool to a member.
    CheckOut {
        /// The member's id.
        member: String,
        /// Loan length in days (1 to 14).
        days: u32,
    },
    /// The member brings the tool back.
    Return,
}

/// Events emitted by [`Tool`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub enum ToolEvent {
    /// The tool joined the library.
    Registered {
        /// What the tool is called.
        name: String,
    },
    /// The tool was lent.
    CheckedOut {
        /// The member who has it.
        member: String,
        /// When it is due back (ms since the Unix epoch).
        due_at_ms: i64,
    },
    /// The tool came back.
    Returned {
        /// When it came back (ms since the Unix epoch).
        at_ms: i64,
    },
}

/// Domain errors for [`Tool`].
#[derive(Clone, Debug, PartialEq, Eq, Error, Serialize, JsonSchema)]
pub enum ToolError {
    /// `Register` on a tool that exists.
    #[error("tool is already registered")]
    AlreadyRegistered,
    /// The name is empty or longer than 80 characters.
    #[error("name must be 1 to 80 characters")]
    InvalidName,
    /// `CheckOut` or `Return` before `Register`.
    #[error("tool is not registered")]
    NotRegistered,
    /// `CheckOut` on a tool that is already lent out.
    #[error("tool is already on loan")]
    AlreadyOnLoan,
    /// The loan is shorter than a day or longer than 14 days.
    #[error("a loan is 1 to 14 days")]
    InvalidLoanLength,
    /// `Return` on a tool that is on the shelf.
    #[error("tool is not on loan")]
    NotOnLoan,
}

impl DomainError for ToolError {
    fn code(&self) -> &'static str {
        match self {
            Self::AlreadyRegistered => "tool.already_registered",
            Self::InvalidName => "tool.invalid_name",
            Self::NotRegistered => "tool.not_registered",
            Self::AlreadyOnLoan => "tool.already_on_loan",
            Self::InvalidLoanLength => "tool.invalid_loan_length",
            Self::NotOnLoan => "tool.not_on_loan",
        }
    }
}

impl Aggregate for Tool {
    const NAME: &'static str = "Tool";
    type Id = String;
    type Command = ToolCommand;
    type Event = ToolEvent;
    type Error = ToolError;

    fn initial() -> Self {
        Self::default()
    }

    fn decide(&self, command: &ToolCommand, ctx: &Ctx) -> Result<Vec<ToolEvent>, ToolError> {
        match (self.status, command) {
            (Status::New, ToolCommand::Register { name }) => {
                let length = name.trim().chars().count();
                if length == 0 || length > 80 {
                    return Err(ToolError::InvalidName);
                }
                Ok(vec![ToolEvent::Registered {
                    name: name.trim().to_owned(),
                }])
            }
            (_, ToolCommand::Register { .. }) => Err(ToolError::AlreadyRegistered),
            (Status::New, _) => Err(ToolError::NotRegistered),
            (Status::Available, ToolCommand::CheckOut { member, days }) => {
                if *days == 0 || *days > MAX_LOAN_DAYS {
                    return Err(ToolError::InvalidLoanLength);
                }
                Ok(vec![ToolEvent::CheckedOut {
                    member: member.clone(),
                    due_at_ms: ctx.now_ms + i64::from(*days) * DAY_MS,
                }])
            }
            (Status::OnLoan, ToolCommand::CheckOut { .. }) => Err(ToolError::AlreadyOnLoan),
            (Status::OnLoan, ToolCommand::Return) => {
                Ok(vec![ToolEvent::Returned { at_ms: ctx.now_ms }])
            }
            (Status::Available, ToolCommand::Return) => Err(ToolError::NotOnLoan),
        }
    }

    fn evolve(&mut self, event: &ToolEvent) {
        match event {
            ToolEvent::Registered { name } => {
                self.status = Status::Available;
                self.name.clone_from(name);
            }
            ToolEvent::CheckedOut { member, due_at_ms } => {
                self.status = Status::OnLoan;
                self.borrower = Some(member.clone());
                self.due_at_ms = Some(*due_at_ms);
            }
            ToolEvent::Returned { .. } => {
                self.status = Status::Available;
                self.borrower = None;
                self.due_at_ms = None;
            }
        }
    }

    fn declaration() -> Declaration {
        Declaration::new()
            .doc("A tool the library owns: on the shelf or on loan to exactly one member.")
            .command(
                CommandDecl::new("Register")
                    .doc("Add a tool to the library.")
                    .emits(["Registered"])
                    .errors(["tool.already_registered", "tool.invalid_name"]),
            )
            .command(
                CommandDecl::new("CheckOut")
                    .doc("Lend the tool to a member for 1 to 14 days.")
                    .emits(["CheckedOut"])
                    .errors([
                        "tool.not_registered",
                        "tool.already_on_loan",
                        "tool.invalid_loan_length",
                    ]),
            )
            .command(
                CommandDecl::new("Return")
                    .doc("The member brings the tool back.")
                    .emits(["Returned"])
                    .errors(["tool.not_registered", "tool.not_on_loan"]),
            )
            .event(EventDecl::new("Registered").doc("The tool joined the library."))
            .event(EventDecl::new("CheckedOut").doc("The tool was lent to a member."))
            .event(EventDecl::new("Returned").doc("The tool came back."))
            .error(ErrorDecl::new("tool.already_registered").http(409))
            .error(
                ErrorDecl::new("tool.invalid_name")
                    .http(422)
                    .hint("Send a name of 1 to 80 characters."),
            )
            .error(
                ErrorDecl::new("tool.not_registered")
                    .http(404)
                    .hint("Send Register first."),
            )
            .error(
                ErrorDecl::new("tool.already_on_loan")
                    .http(409)
                    .hint("Wait for the tool to be returned."),
            )
            .error(
                ErrorDecl::new("tool.invalid_loan_length")
                    .http(422)
                    .hint("Ask for 1 to 14 days."),
            )
            .error(ErrorDecl::new("tool.not_on_loan").http(409))
    }

    fn invariants() -> Vec<Invariant<Self>> {
        vec![Invariant::new(
            "on_loan_has_one_borrower",
            "A tool is on loan exactly when it has a borrower and a due date.",
            |t| {
                (t.status == Status::OnLoan) == t.borrower.is_some()
                    && t.borrower.is_some() == t.due_at_ms.is_some()
            },
        )]
    }
}

fn registered(name: &str) -> ToolEvent {
    ToolEvent::Registered { name: name.into() }
}

fn checked_out(member: &str, due_at_ms: i64) -> ToolEvent {
    ToolEvent::CheckedOut {
        member: member.into(),
        due_at_ms,
    }
}

impl Spec for Tool {
    fn scenarios() -> Vec<Scenario<Self>> {
        use ToolCommand as C;
        use ToolEvent as E;
        vec![
            Self::scenario("Register a tool")
                .when(C::Register {
                    name: "  Cordless drill ".into(),
                })
                .then_events([registered("Cordless drill")])
                .then_state("it is on the shelf", |t| t.status == Status::Available),
            Self::scenario("Check out an available tool for a week")
                .given([registered("Cordless drill")])
                .at(1_000_000)
                .when(C::CheckOut {
                    member: "ada".into(),
                    days: 7,
                })
                .then_events([checked_out("ada", 1_000_000 + 7 * DAY_MS)])
                .then_state("on loan to ada", |t| {
                    t.status == Status::OnLoan && t.borrower.as_deref() == Some("ada")
                }),
            Self::scenario("Return a tool that is on loan")
                .given([registered("Cordless drill"), checked_out("ada", 5)])
                .at(9)
                .when(C::Return)
                .then_events([E::Returned { at_ms: 9 }])
                .then_state("back on the shelf", |t| {
                    t.status == Status::Available && t.borrower.is_none()
                }),
            Self::scenario("Registering a tool twice is rejected")
                .given([registered("Cordless drill")])
                .when(C::Register {
                    name: "Again".into(),
                })
                .then_error("tool.already_registered"),
            Self::scenario("A blank name is rejected")
                .when(C::Register {
                    name: "   ".into(),
                })
                .then_error("tool.invalid_name"),
            Self::scenario("An unregistered tool cannot be checked out")
                .when(C::CheckOut {
                    member: "ada".into(),
                    days: 7,
                })
                .then_error("tool.not_registered"),
            Self::scenario("A tool already on loan cannot be checked out again")
                .given([registered("Cordless drill"), checked_out("ada", 5)])
                .when(C::CheckOut {
                    member: "grace".into(),
                    days: 3,
                })
                .then_error("tool.already_on_loan"),
            Self::scenario("A loan of 15 days is rejected")
                .given([registered("Cordless drill")])
                .when(C::CheckOut {
                    member: "ada".into(),
                    days: 15,
                })
                .then_error("tool.invalid_loan_length"),
            Self::scenario("A loan of zero days is rejected")
                .given([registered("Cordless drill")])
                .when(C::CheckOut {
                    member: "ada".into(),
                    days: 0,
                })
                .then_error("tool.invalid_loan_length"),
            Self::scenario("An unregistered tool cannot be returned")
                .when(C::Return)
                .then_error("tool.not_registered"),
            Self::scenario("A tool on the shelf cannot be returned")
                .given([registered("Cordless drill")])
                .when(C::Return)
                .then_error("tool.not_on_loan"),
        ]
    }
}

/// Everything registered in this application. A tool's loan history is the audit trail the
/// librarians asked for, so `Tool` is event-sourced.
pub fn app() -> App {
    App::new("toolshed")
        .runner("cargo triad")
        .aggregate::<Tool>(Persistence::EventSourced)
}
