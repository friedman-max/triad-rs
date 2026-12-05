//! `FollowUp`: something to do for a customer by a date. The stream id is minted when the
//! follow-up is scheduled.

use thiserror::Error;
use triad_core::blocks::{Aggregate, AggregateBlock, Command, aggregate, command};
use triad_core::prelude::*;

use crate::shared::parse_day;

/// A follow-up.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FollowUp {
    /// Scheduled.
    pub open: bool,
    /// Done.
    pub done: bool,
    /// Customer.
    pub customer_id: String,
    /// Due date, `YYYY-MM-DD`.
    pub due_on: String,
}

/// Errors from [`FollowUp`].
#[derive(Clone, Debug, PartialEq, Eq, Error, Serialize, JsonSchema)]
pub enum FollowUpError {
    /// Scheduling a follow-up that exists.
    #[error("this follow-up is already scheduled")]
    AlreadyScheduled,
    /// Not a date.
    #[error("pick a due date")]
    InvalidDate,
    /// Blank or too long.
    #[error("say what to do, in up to 500 characters")]
    InvalidNote,
    /// Completing a follow-up that is not open.
    #[error("this follow-up is not open")]
    NotOpen,
}

impl DomainError for FollowUpError {
    fn code(&self) -> &'static str {
        match self {
            Self::AlreadyScheduled => "follow_up.already_scheduled",
            Self::InvalidDate => "follow_up.invalid_date",
            Self::InvalidNote => "follow_up.invalid_note",
            Self::NotOpen => "follow_up.not_open",
        }
    }
}

/// A follow-up was scheduled.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Scheduled {
    /// Customer.
    pub customer_id: String,
    /// Due date, `YYYY-MM-DD`.
    pub due_on: String,
    /// What to do.
    pub note: String,
    /// Who scheduled it.
    pub owner: String,
}

/// A follow-up was done.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Completed {
    /// What happened.
    pub outcome: String,
    /// When.
    pub at_ms: i64,
}

triad_core::events! {
    /// Events of [`FollowUp`].
    pub enum FollowUpEvent for FollowUp {
        /// A follow-up was scheduled.
        Scheduled,
        /// A follow-up was done.
        Completed,
    }
}

/// Schedule a follow-up for a customer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Schedule {
    /// Customer.
    pub customer_id: String,
    /// Due date, `YYYY-MM-DD`.
    pub due_on: String,
    /// What to do.
    pub note: String,
}

/// Mark the follow-up done.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Complete {
    /// What happened (may be blank).
    pub outcome: String,
}

triad_core::commands! {
    /// Commands of [`FollowUp`].
    pub enum FollowUpCommand for FollowUp {
        /// Schedule a follow-up.
        Schedule,
        /// Mark it done.
        Complete,
    }
}

impl Aggregate for FollowUp {
    const NAME: &'static str = "FollowUp";
    type Id = String;
    type Event = FollowUpEvent;
    type Error = FollowUpError;

    fn initial() -> Self {
        Self::default()
    }
}

fn schedule_input() -> Schedule {
    Schedule {
        customer_id: "cus_1".into(),
        due_on: "2026-12-12".into(),
        note: "Ask how the new bed is working out".into(),
    }
}

fn scheduled() -> FollowUpEvent {
    Scheduled {
        customer_id: "cus_1".into(),
        due_on: "2026-12-12".into(),
        note: "Ask about the bed".into(),
        owner: "Store admin".into(),
    }
    .into()
}

fn schedule() -> Command<FollowUp, Schedule> {
    command::<FollowUp>("Schedule")
        .summary("Schedule a follow-up")
        .description("Something to do for a customer by a date.")
        .input::<Schedule>()
        .emits::<Scheduled>()
        .rejects(FollowUpError::AlreadyScheduled, 409, "Use a new id.")
        .rejects(
            FollowUpError::InvalidDate,
            422,
            "Send a date as YYYY-MM-DD.",
        )
        .rejects(FollowUpError::InvalidNote, 422, "Send 1 to 500 characters.")
        .decide_with_ctx(|follow_up, input, ctx| {
            if follow_up.open || follow_up.done {
                return Err(FollowUpError::AlreadyScheduled);
            }
            parse_day(input.due_on.trim()).ok_or(FollowUpError::InvalidDate)?;
            let note = input.note.trim();
            if note.is_empty() || note.chars().count() > 500 {
                return Err(FollowUpError::InvalidNote);
            }
            Ok(Scheduled {
                customer_id: input.customer_id.clone(),
                due_on: input.due_on.trim().to_owned(),
                note: note.to_owned(),
                owner: ctx.actor.clone().unwrap_or_else(|| "Store admin".into()),
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Schedule a follow-up")
                    .when(schedule_input())
                    .then("command emits Scheduled")
                    .and(r#"event has owner "Store admin""#)
                    .and("state has open true"),
                scenario("Scheduling twice is rejected")
                    .given_events([scheduled()])
                    .when(schedule_input())
                    .then("command is rejected with already_scheduled"),
                scenario("A due date that is not a date is rejected")
                    .when(Schedule {
                        due_on: "next week".into(),
                        ..schedule_input()
                    })
                    .then("command is rejected with invalid_date"),
                scenario("A blank note is rejected")
                    .when(Schedule {
                        note: " ".into(),
                        ..schedule_input()
                    })
                    .then("command is rejected with invalid_note"),
            ]
        })
}

fn complete() -> Command<FollowUp, Complete> {
    command::<FollowUp>("Complete")
        .summary("Complete a follow-up")
        .description("Marks it done, with what happened.")
        .input::<Complete>()
        .emits::<Completed>()
        .rejects(
            FollowUpError::NotOpen,
            409,
            "Only an open follow-up is completed.",
        )
        .decide_with_ctx(|follow_up, input, ctx| {
            if !follow_up.open {
                return Err(FollowUpError::NotOpen);
            }
            Ok(Completed {
                outcome: input.outcome.trim().to_owned(),
                at_ms: ctx.now_ms,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Complete an open follow-up")
                    .given_events([scheduled()])
                    .when(Complete {
                        outcome: "Loves it".into(),
                    })
                    .then("command emits Completed")
                    .and("state has done true")
                    .and("state has open false"),
                scenario("Completing twice is rejected")
                    .given_events([
                        scheduled(),
                        Completed {
                            outcome: String::new(),
                            at_ms: 1,
                        }
                        .into(),
                    ])
                    .when(Complete {
                        outcome: String::new(),
                    })
                    .then("command is rejected with not_open"),
            ]
        })
}

/// The follow-up block.
pub fn follow_up() -> AggregateBlock<FollowUp> {
    aggregate::<FollowUp>()
        .doc("A follow-up: something to do for a customer by a date.")
        .evolve(|follow_up, event| match event {
            FollowUpEvent::Scheduled(e) => {
                follow_up.open = true;
                follow_up.customer_id.clone_from(&e.customer_id);
                follow_up.due_on.clone_from(&e.due_on);
            }
            FollowUpEvent::Completed(_) => {
                follow_up.open = false;
                follow_up.done = true;
            }
        })
        .invariant(
            "open_or_done",
            "A follow-up is never both open and done.",
            |f| !(f.open && f.done),
        )
        .command(schedule())
        .command(complete())
}

triad_core::bind_aggregate!(FollowUp, FollowUpCommand, follow_up);
