//! A subscription and the dunning process that watches it.
//!
//! The runner, the clock, and the timer live outside this crate. `decide` only records what it
//! was asked. See `docs/patterns.md` and `crates/triad-runtime/tests/dunning.rs`.

use thiserror::Error;
use triad_core::prelude::*;

/// A subscription that can be on trial, suspended, or ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Subscription {
    phase: Phase,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
enum Phase {
    New,
    Trial,
    Suspended,
    Ended,
}

/// Commands for [`Subscription`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub enum SubscriptionCommand {
    /// Open a trial that the scheduler should end at `ends_ms`.
    StartTrial {
        /// Logical trial end, milliseconds since the Unix epoch.
        ends_ms: i64,
    },
    /// A payment attempt failed.
    FailPayment {
        /// Provider payment id. Repeated ids are still events; dunning dedupes them.
        payment_id: String,
    },
    /// Stop the subscription after dunning gives up.
    Suspend,
    /// The trial clock fired.
    EndTrial,
}

/// Events from [`Subscription`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub enum SubscriptionEvent {
    /// A trial began.
    TrialStarted {
        /// Logical trial end.
        ends_ms: i64,
    },
    /// A payment failed.
    PaymentFailed {
        /// Provider payment id.
        payment_id: String,
    },
    /// The subscription was suspended.
    Suspended,
    /// The trial ended on schedule.
    TrialEnded,
}

/// Errors from [`Subscription`].
#[derive(Clone, Debug, PartialEq, Error, Serialize, JsonSchema)]
pub enum SubscriptionError {
    /// StartTrial on a subscription that already left `New`.
    #[error("subscription already started")]
    AlreadyStarted,
    /// A billing command arrived before a trial or after it stopped.
    #[error("subscription is not billable")]
    NotBillable,
    /// EndTrial when the subscription is not on trial.
    #[error("subscription is not on trial")]
    NotInTrial,
}

impl DomainError for SubscriptionError {
    fn code(&self) -> &'static str {
        match self {
            Self::AlreadyStarted => "subscription.already_started",
            Self::NotBillable => "subscription.not_billable",
            Self::NotInTrial => "subscription.not_in_trial",
        }
    }
}

impl Aggregate for Subscription {
    const NAME: &'static str = "Subscription";
    type Id = String;
    type Command = SubscriptionCommand;
    type Event = SubscriptionEvent;
    type Error = SubscriptionError;

    fn initial() -> Self {
        Self { phase: Phase::New }
    }

    fn decide(&self, command: &Self::Command, _ctx: &Ctx) -> Result<Vec<Self::Event>, Self::Error> {
        use SubscriptionCommand::*;
        match (&self.phase, command) {
            (Phase::New, StartTrial { ends_ms }) => {
                Ok(vec![SubscriptionEvent::TrialStarted { ends_ms: *ends_ms }])
            }
            (_, StartTrial { .. }) => Err(SubscriptionError::AlreadyStarted),
            (Phase::Trial, FailPayment { payment_id }) => {
                Ok(vec![SubscriptionEvent::PaymentFailed {
                    payment_id: payment_id.clone(),
                }])
            }
            (_, FailPayment { .. }) => Err(SubscriptionError::NotBillable),
            (Phase::Trial, Suspend) => Ok(vec![SubscriptionEvent::Suspended]),
            (_, Suspend) => Err(SubscriptionError::NotBillable),
            (Phase::Trial, EndTrial) => Ok(vec![SubscriptionEvent::TrialEnded]),
            (_, EndTrial) => Err(SubscriptionError::NotInTrial),
        }
    }

    fn evolve(&mut self, event: &Self::Event) {
        self.phase = match event {
            SubscriptionEvent::TrialStarted { .. } | SubscriptionEvent::PaymentFailed { .. } => {
                Phase::Trial
            }
            SubscriptionEvent::Suspended => Phase::Suspended,
            SubscriptionEvent::TrialEnded => Phase::Ended,
        };
    }

    fn declaration() -> Declaration {
        Declaration::new()
            .doc("A subscription on trial, and the commands a dunning process sends it.")
            .command(
                CommandDecl::new("StartTrial")
                    .doc("Open a trial.")
                    .emits(["TrialStarted"])
                    .errors(["subscription.already_started"]),
            )
            .command(
                CommandDecl::new("FailPayment")
                    .doc("Record a failed payment attempt.")
                    .emits(["PaymentFailed"])
                    .errors(["subscription.not_billable"]),
            )
            .command(
                CommandDecl::new("Suspend")
                    .doc("Suspend after dunning escalates.")
                    .emits(["Suspended"])
                    .errors(["subscription.not_billable"]),
            )
            .command(
                CommandDecl::new("EndTrial")
                    .doc("End the trial when its timer fires.")
                    .emits(["TrialEnded"])
                    .errors(["subscription.not_in_trial"]),
            )
            .event(EventDecl::new("TrialStarted").doc("A trial began."))
            .event(EventDecl::new("PaymentFailed").doc("A payment failed."))
            .event(EventDecl::new("Suspended").doc("The subscription was suspended."))
            .event(EventDecl::new("TrialEnded").doc("The trial ended."))
            .error(ErrorDecl::new("subscription.already_started").http(409))
            .error(ErrorDecl::new("subscription.not_billable").http(409))
            .error(ErrorDecl::new("subscription.not_in_trial").http(409))
    }
}

impl Spec for Subscription {
    fn scenarios() -> Vec<Scenario<Self>> {
        use SubscriptionCommand::*;
        use SubscriptionEvent::*;
        vec![
            Self::scenario("a trial can start")
                .when(StartTrial { ends_ms: 1_000 })
                .then_events([TrialStarted { ends_ms: 1_000 }]),
            Self::scenario("starting twice is rejected")
                .given([TrialStarted { ends_ms: 1_000 }])
                .when(StartTrial { ends_ms: 2_000 })
                .then_error("subscription.already_started"),
            Self::scenario("a payment can fail during a trial")
                .given([TrialStarted { ends_ms: 1_000 }])
                .when(FailPayment {
                    payment_id: "pay-1".into(),
                })
                .then_events([PaymentFailed {
                    payment_id: "pay-1".into(),
                }]),
            Self::scenario("a payment cannot fail before the trial")
                .when(FailPayment {
                    payment_id: "pay-1".into(),
                })
                .then_error("subscription.not_billable"),
            Self::scenario("dunning can suspend a trial")
                .given([TrialStarted { ends_ms: 1_000 }])
                .when(Suspend)
                .then_events([Suspended]),
            Self::scenario("suspend before a trial is rejected")
                .when(Suspend)
                .then_error("subscription.not_billable"),
            Self::scenario("the trial timer ends it")
                .given([TrialStarted { ends_ms: 1_000 }])
                .when(EndTrial)
                .then_events([TrialEnded]),
            Self::scenario("ending a subscription that is not on trial is rejected")
                .when(EndTrial)
                .then_error("subscription.not_in_trial"),
        ]
    }
}

/// The process that counts failed payments for one subscription.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Dunning {
    seen: Vec<String>,
    escalated: bool,
}

/// Commands for [`Dunning`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub enum DunningCommand {
    /// Count a failed payment. The same id does nothing. The third distinct id escalates.
    NoteFailure {
        /// Provider payment id.
        payment_id: String,
    },
    /// Forget the failures after the subscription is healthy again.
    Clear,
}

/// Events from [`Dunning`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub enum DunningEvent {
    /// A new failure was counted.
    FailureNoted {
        /// Provider payment id.
        payment_id: String,
    },
    /// Three distinct failures; the subscription should be suspended.
    Escalated,
    /// The count was reset.
    Cleared,
}

/// Errors from [`Dunning`].
#[derive(Clone, Debug, PartialEq, Error, Serialize, JsonSchema)]
pub enum DunningError {
    /// NoteFailure after escalation.
    #[error("dunning is already escalated")]
    AlreadyEscalated,
    /// Clear when there is nothing to forget.
    #[error("dunning has nothing to clear")]
    Empty,
}

impl DomainError for DunningError {
    fn code(&self) -> &'static str {
        match self {
            Self::AlreadyEscalated => "dunning.already_escalated",
            Self::Empty => "dunning.empty",
        }
    }
}

impl Aggregate for Dunning {
    const NAME: &'static str = "Dunning";
    type Id = String;
    type Command = DunningCommand;
    type Event = DunningEvent;
    type Error = DunningError;

    fn initial() -> Self {
        Self {
            seen: Vec::new(),
            escalated: false,
        }
    }

    fn decide(&self, command: &Self::Command, _ctx: &Ctx) -> Result<Vec<Self::Event>, Self::Error> {
        match command {
            DunningCommand::NoteFailure { .. } if self.escalated => {
                Err(DunningError::AlreadyEscalated)
            }
            DunningCommand::NoteFailure { payment_id }
                if self.seen.iter().any(|id| id == payment_id) =>
            {
                Ok(Vec::new())
            }
            DunningCommand::NoteFailure { payment_id } => {
                let mut events = vec![DunningEvent::FailureNoted {
                    payment_id: payment_id.clone(),
                }];
                if self.seen.len() + 1 == 3 {
                    events.push(DunningEvent::Escalated);
                }
                Ok(events)
            }
            DunningCommand::Clear if self.seen.is_empty() && !self.escalated => {
                Err(DunningError::Empty)
            }
            DunningCommand::Clear => Ok(vec![DunningEvent::Cleared]),
        }
    }

    fn evolve(&mut self, event: &Self::Event) {
        match event {
            DunningEvent::FailureNoted { payment_id } => {
                if !self.seen.iter().any(|id| id == payment_id) && self.seen.len() < 3 {
                    self.seen.push(payment_id.clone());
                }
            }
            DunningEvent::Escalated => self.escalated = true,
            DunningEvent::Cleared => {
                self.seen.clear();
                self.escalated = false;
            }
        }
    }

    fn invariants() -> Vec<Invariant<Self>> {
        vec![Invariant::new(
            "at_most_three_failures",
            "Dunning remembers at most three distinct payment ids.",
            |state| state.seen.len() <= 3,
        )]
    }

    fn declaration() -> Declaration {
        Declaration::new()
            .doc("Counts failed payments for one subscription and escalates on the third.")
            .command(
                CommandDecl::new("NoteFailure")
                    .doc("Count a failed payment.")
                    .emits(["FailureNoted", "Escalated"])
                    .errors(["dunning.already_escalated"]),
            )
            .command(
                CommandDecl::new("Clear")
                    .doc("Reset the count.")
                    .emits(["Cleared"])
                    .errors(["dunning.empty"]),
            )
            .event(EventDecl::new("FailureNoted").doc("A new failure was counted."))
            .event(EventDecl::new("Escalated").doc("Three failures; suspend the subscription."))
            .event(EventDecl::new("Cleared").doc("The count was reset."))
            .error(ErrorDecl::new("dunning.already_escalated").http(409))
            .error(ErrorDecl::new("dunning.empty").http(409))
    }
}

impl Spec for Dunning {
    fn scenarios() -> Vec<Scenario<Self>> {
        use DunningCommand::*;
        use DunningEvent::*;
        vec![
            Self::scenario("the first failure is noted")
                .when(NoteFailure {
                    payment_id: "pay-1".into(),
                })
                .then_events([FailureNoted {
                    payment_id: "pay-1".into(),
                }]),
            Self::scenario("the same payment is ignored")
                .given([FailureNoted {
                    payment_id: "pay-1".into(),
                }])
                .when(NoteFailure {
                    payment_id: "pay-1".into(),
                })
                .then_no_events(),
            Self::scenario("the third failure escalates")
                .given([
                    FailureNoted {
                        payment_id: "pay-1".into(),
                    },
                    FailureNoted {
                        payment_id: "pay-2".into(),
                    },
                ])
                .when(NoteFailure {
                    payment_id: "pay-3".into(),
                })
                .then_events([
                    FailureNoted {
                        payment_id: "pay-3".into(),
                    },
                    Escalated,
                ]),
            Self::scenario("a failure after escalation is rejected")
                .given([
                    FailureNoted {
                        payment_id: "pay-1".into(),
                    },
                    FailureNoted {
                        payment_id: "pay-2".into(),
                    },
                    FailureNoted {
                        payment_id: "pay-3".into(),
                    },
                    Escalated,
                ])
                .when(NoteFailure {
                    payment_id: "pay-4".into(),
                })
                .then_error("dunning.already_escalated"),
            Self::scenario("clear resets the count")
                .given([FailureNoted {
                    payment_id: "pay-1".into(),
                }])
                .when(Clear)
                .then_events([Cleared]),
            Self::scenario("clear on an empty process is rejected")
                .when(Clear)
                .then_error("dunning.empty"),
        ]
    }
}

/// The billing context: the subscription and its dunning process.
pub fn app() -> App {
    App::new("dunning")
        .aggregate::<Subscription>(Persistence::EventSourced)
        .aggregate::<Dunning>(Persistence::StateStored)
}
