//! `Supplier`: who the shop buys from. The stream id is a slug (`sup-northwood`).

use thiserror::Error;
use triad_core::blocks::{Aggregate, AggregateBlock, Command, aggregate, command};
use triad_core::prelude::*;

use crate::shared::is_email;

/// A supplier.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Supplier {
    /// Registered.
    pub registered: bool,
    /// Days from order to delivery.
    pub lead_time_days: u32,
}

/// Errors from [`Supplier`].
#[derive(Clone, Debug, PartialEq, Eq, Error, Serialize, JsonSchema)]
pub enum SupplierError {
    /// Registering twice.
    #[error("this supplier is already registered")]
    AlreadyRegistered,
    /// Updating a supplier that does not exist.
    #[error("no supplier with that id")]
    NotRegistered,
    /// Blank name.
    #[error("enter the supplier's name")]
    MissingName,
    /// Not an email address.
    #[error("enter an email address for orders")]
    InvalidEmail,
    /// Lead time of zero or over 120 days.
    #[error("lead time must be 1 to 120 days")]
    InvalidLeadTime,
}

impl DomainError for SupplierError {
    fn code(&self) -> &'static str {
        match self {
            Self::AlreadyRegistered => "supplier.already_registered",
            Self::NotRegistered => "supplier.not_registered",
            Self::MissingName => "supplier.missing_name",
            Self::InvalidEmail => "supplier.invalid_email",
            Self::InvalidLeadTime => "supplier.invalid_lead_time",
        }
    }
}

/// A supplier was registered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Registered {
    /// Name.
    pub name: String,
    /// Email for purchase orders.
    pub email: String,
    /// Days from order to delivery.
    pub lead_time_days: u32,
}

/// A supplier's terms changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TermsUpdated {
    /// Email for purchase orders.
    pub email: String,
    /// Days from order to delivery.
    pub lead_time_days: u32,
}

triad_core::events! {
    /// Events of [`Supplier`].
    pub enum SupplierEvent for Supplier {
        /// A supplier was registered.
        Registered,
        /// A supplier's terms changed.
        TermsUpdated,
    }
}

/// Register a supplier.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Register {
    /// Name.
    pub name: String,
    /// Email for purchase orders.
    pub email: String,
    /// Days from order to delivery.
    pub lead_time_days: u32,
}

/// Change a supplier's email or lead time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct UpdateTerms {
    /// Email for purchase orders.
    pub email: String,
    /// Days from order to delivery.
    pub lead_time_days: u32,
}

triad_core::commands! {
    /// Commands of [`Supplier`].
    pub enum SupplierCommand for Supplier {
        /// Register a supplier.
        Register,
        /// Change email or lead time.
        UpdateTerms,
    }
}

impl Aggregate for Supplier {
    const NAME: &'static str = "Supplier";
    type Id = String;
    type Event = SupplierEvent;
    type Error = SupplierError;

    fn initial() -> Self {
        Self::default()
    }
}

fn check_terms(email: &str, lead_time_days: u32) -> Result<(), SupplierError> {
    if !is_email(email) {
        return Err(SupplierError::InvalidEmail);
    }
    if lead_time_days == 0 || lead_time_days > 120 {
        return Err(SupplierError::InvalidLeadTime);
    }
    Ok(())
}

fn register_input() -> Register {
    Register {
        name: "Northwood Pet Supply".into(),
        email: "orders@northwood.example".into(),
        lead_time_days: 5,
    }
}

fn registered() -> SupplierEvent {
    let r = register_input();
    Registered {
        name: r.name,
        email: r.email,
        lead_time_days: r.lead_time_days,
    }
    .into()
}

fn register() -> Command<Supplier, Register> {
    command::<Supplier>("Register")
        .summary("Register a supplier")
        .description("A supplier the shop can send purchase orders to.")
        .input::<Register>()
        .emits::<Registered>()
        .rejects(
            SupplierError::AlreadyRegistered,
            409,
            "Update the terms instead.",
        )
        .rejects(SupplierError::MissingName, 422, "Send a name.")
        .rejects(SupplierError::InvalidEmail, 422, "Send an email address.")
        .rejects(SupplierError::InvalidLeadTime, 422, "Send 1 to 120 days.")
        .decide(|supplier, input| {
            if supplier.registered {
                return Err(SupplierError::AlreadyRegistered);
            }
            if input.name.trim().is_empty() {
                return Err(SupplierError::MissingName);
            }
            check_terms(&input.email, input.lead_time_days)?;
            Ok(Registered {
                name: input.name.trim().to_owned(),
                email: input.email.trim().to_lowercase(),
                lead_time_days: input.lead_time_days,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Register a supplier")
                    .when(register_input())
                    .then("command emits Registered")
                    .and("state has lead_time_days 5"),
                scenario("Registering twice is rejected")
                    .given_events([registered()])
                    .when(register_input())
                    .then("command is rejected with already_registered"),
                scenario("A blank name is rejected")
                    .when(Register {
                        name: " ".into(),
                        ..register_input()
                    })
                    .then("command is rejected with missing_name"),
                scenario("A bad email is rejected")
                    .when(Register {
                        email: "orders".into(),
                        ..register_input()
                    })
                    .then("command is rejected with invalid_email"),
                scenario("A lead time of zero is rejected")
                    .when(Register {
                        lead_time_days: 0,
                        ..register_input()
                    })
                    .then("command is rejected with invalid_lead_time"),
            ]
        })
}

fn update_terms() -> Command<Supplier, UpdateTerms> {
    command::<Supplier>("UpdateTerms")
        .summary("Update terms")
        .description("Changes the order email or lead time.")
        .input::<UpdateTerms>()
        .emits::<TermsUpdated>()
        .rejects(
            SupplierError::NotRegistered,
            404,
            "Register the supplier first.",
        )
        .rejects(SupplierError::InvalidEmail, 422, "Send an email address.")
        .rejects(SupplierError::InvalidLeadTime, 422, "Send 1 to 120 days.")
        .decide(|supplier, input| {
            if !supplier.registered {
                return Err(SupplierError::NotRegistered);
            }
            check_terms(&input.email, input.lead_time_days)?;
            Ok(TermsUpdated {
                email: input.email.trim().to_lowercase(),
                lead_time_days: input.lead_time_days,
            })
        })
        .behaviors(|scenario| {
            let ok = UpdateTerms {
                email: "po@northwood.example".into(),
                lead_time_days: 7,
            };
            vec![
                scenario("Update terms")
                    .given_events([registered()])
                    .when(ok.clone())
                    .then("command emits TermsUpdated")
                    .and("state has lead_time_days 7"),
                scenario("Updating an unknown supplier is rejected")
                    .when(ok.clone())
                    .then("command is rejected with not_registered"),
                scenario("Updating to a bad email is rejected")
                    .given_events([registered()])
                    .when(UpdateTerms {
                        email: "po".into(),
                        ..ok.clone()
                    })
                    .then("command is rejected with invalid_email"),
                scenario("Updating to a lead time over 120 days is rejected")
                    .given_events([registered()])
                    .when(UpdateTerms {
                        lead_time_days: 121,
                        ..ok
                    })
                    .then("command is rejected with invalid_lead_time"),
            ]
        })
}

/// The supplier block.
pub fn supplier() -> AggregateBlock<Supplier> {
    aggregate::<Supplier>()
        .doc("A supplier the shop buys from.")
        .evolve(|supplier, event| match event {
            SupplierEvent::Registered(e) => {
                supplier.registered = true;
                supplier.lead_time_days = e.lead_time_days;
            }
            SupplierEvent::TermsUpdated(e) => supplier.lead_time_days = e.lead_time_days,
        })
        .command(register())
        .command(update_terms())
}

triad_core::bind_aggregate!(Supplier, SupplierCommand, supplier);
