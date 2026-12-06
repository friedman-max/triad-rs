//! `Customer`: who bought what, and the notes the shop keeps about them. The stream id is the
//! customer id from the shopper's cookie; the record starts with the first purchase.

use std::collections::BTreeSet;

use thiserror::Error;
use triad_core::blocks::{Aggregate, AggregateBlock, Command, aggregate, command};
use triad_core::prelude::*;

use crate::access;
use crate::cart::postal_code;
use crate::shared::is_email;

/// Longest note.
pub const MAX_NOTE: usize = 2_000;
/// Addresses on one profile.
pub const MAX_ADDRESSES: usize = 5;

/// A saved address.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Address {
    /// Stable id, minted by the page.
    pub id: String,
    /// "Home", "Work".
    pub label: String,
    /// Street.
    pub line: String,
    /// City.
    pub city: String,
    /// Postal code, normalized.
    pub postal_code: String,
    /// Pre-selected at checkout.
    pub default: bool,
}

/// A customer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Customer {
    /// Has bought at least once.
    pub known: bool,
    /// Has an account (signed up). A guest who only checked out is known but not registered.
    pub registered: bool,
    /// Name on the account, or from the latest purchase when they have not signed up.
    pub name: String,
    /// Account email.
    pub email: String,
    /// Phone, optional.
    pub phone: String,
    /// Address book.
    pub addresses: Vec<Address>,
    /// Orders already credited, so a retried credit is refused.
    pub orders: BTreeSet<String>,
    /// Lifetime spend, in cents.
    pub spent_cents: u64,
    /// Notes kept.
    pub notes: u32,
}

/// Errors from [`Customer`].
#[derive(Clone, Debug, PartialEq, Eq, Error, Serialize, JsonSchema)]
pub enum CustomerError {
    /// The order was already credited.
    #[error("this order was already recorded")]
    AlreadyRecorded,
    /// No purchase yet, so no record to note on.
    #[error("no customer with that id")]
    Unknown,
    /// Blank or too long.
    #[error("write a note of up to 2,000 characters")]
    InvalidNote,
    /// Signing up twice.
    #[error("this customer already has an account")]
    AlreadyRegistered,
    /// Profile or address before sign-up.
    #[error("sign up before saving a profile")]
    NotRegistered,
    /// Not an email address.
    #[error("enter an email address like maya@example.com")]
    InvalidEmail,
    /// Blank name.
    #[error("enter your name")]
    MissingName,
    /// Street, city or postal code.
    #[error("enter a street, city and postal code")]
    InvalidAddress,
    /// More than five addresses.
    #[error("you can keep up to 5 addresses")]
    TooManyAddresses,
    /// Removing an address that is not there.
    #[error("that address is not on the profile")]
    NoSuchAddress,
    /// The caller's role cannot write a note.
    #[error("your role cannot do that")]
    Forbidden,
}

impl DomainError for CustomerError {
    fn code(&self) -> &'static str {
        match self {
            Self::AlreadyRecorded => "customer.already_recorded",
            Self::Unknown => "customer.unknown",
            Self::InvalidNote => "customer.invalid_note",
            Self::AlreadyRegistered => "customer.already_registered",
            Self::NotRegistered => "customer.not_registered",
            Self::InvalidEmail => "customer.invalid_email",
            Self::MissingName => "customer.missing_name",
            Self::InvalidAddress => "customer.invalid_address",
            Self::TooManyAddresses => "customer.too_many_addresses",
            Self::NoSuchAddress => "customer.no_such_address",
            Self::Forbidden => "customer.forbidden",
        }
    }
}

/// A paid order was credited to the customer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PurchaseRecorded {
    /// Order.
    pub order_id: String,
    /// Name given at checkout.
    pub name: String,
    /// Email given at checkout.
    pub email: String,
    /// City given at checkout.
    pub city: String,
    /// Total, in cents.
    pub total_cents: u64,
    /// When.
    pub at_ms: i64,
}

/// The shopper created an account. The password is not on this event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Registered {
    /// Name.
    pub name: String,
    /// Email.
    pub email: String,
    /// When.
    pub at_ms: i64,
}

/// The shopper edited their profile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileUpdated {
    /// Name.
    pub name: String,
    /// Email.
    pub email: String,
    /// Phone, possibly empty.
    pub phone: String,
}

/// An address was saved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AddressSaved {
    /// The address.
    pub address: Address,
}

/// An address was removed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AddressRemoved {
    /// Address id.
    pub address_id: String,
}

/// Someone at the shop wrote a note.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoteAdded {
    /// The note.
    pub body: String,
    /// Who wrote it.
    pub author: String,
    /// When.
    pub at_ms: i64,
}

triad_core::events! {
    /// Events of [`Customer`].
    pub enum CustomerEvent for Customer {
        /// A paid order was credited.
        PurchaseRecorded,
        /// The shopper created an account.
        Registered,
        /// The shopper edited their profile.
        ProfileUpdated,
        /// An address was saved.
        AddressSaved,
        /// An address was removed.
        AddressRemoved,
        /// Someone at the shop wrote a note.
        NoteAdded,
    }
}

/// Credit a paid order. Sent by the checkout process.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RecordPurchase {
    /// Order.
    pub order_id: String,
    /// Name given at checkout.
    pub name: String,
    /// Email given at checkout.
    pub email: String,
    /// City given at checkout.
    pub city: String,
    /// Total, in cents.
    pub total_cents: u64,
}

/// Create the account. The web adapter hashes the password and stores it beside the log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Register {
    /// Name.
    pub name: String,
    /// Email.
    pub email: String,
}

/// Edit the profile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct UpdateProfile {
    /// Name.
    pub name: String,
    /// Email.
    pub email: String,
    /// Phone, optional.
    pub phone: String,
}

/// Save an address. The same id replaces the old one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SaveAddress {
    /// Address id.
    pub id: String,
    /// Label.
    pub label: String,
    /// Street.
    pub line: String,
    /// City.
    pub city: String,
    /// Postal code.
    pub postal_code: String,
    /// Make this the default.
    pub default: bool,
}

/// Remove an address.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RemoveAddress {
    /// Address id.
    pub id: String,
}

/// Write a note on the customer's record (back office).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AddNote {
    /// The note.
    pub body: String,
}

triad_core::commands! {
    /// Commands of [`Customer`].
    pub enum CustomerCommand for Customer {
        /// Credit a paid order.
        RecordPurchase,
        /// Create an account.
        Register,
        /// Edit the profile.
        UpdateProfile,
        /// Save an address.
        SaveAddress,
        /// Remove an address.
        RemoveAddress,
        /// Write a note.
        AddNote,
    }
}

impl Aggregate for Customer {
    const NAME: &'static str = "Customer";
    type Id = String;
    type Event = CustomerEvent;
    type Error = CustomerError;

    fn initial() -> Self {
        Self::default()
    }
}

fn purchase(order_id: &str) -> RecordPurchase {
    RecordPurchase {
        order_id: order_id.into(),
        name: "Maya Chen".into(),
        email: "maya@example.com".into(),
        city: "Vancouver".into(),
        total_cents: 6_499,
    }
}

fn recorded(order_id: &str) -> CustomerEvent {
    let p = purchase(order_id);
    PurchaseRecorded {
        order_id: p.order_id,
        name: p.name,
        email: p.email,
        city: p.city,
        total_cents: p.total_cents,
        at_ms: 1,
    }
    .into()
}

fn record_purchase() -> Command<Customer, RecordPurchase> {
    command::<Customer>("RecordPurchase")
        .summary("Credit a purchase")
        .description("Adds a paid order to the customer's history and lifetime spend; the first one creates the record.")
        .input::<RecordPurchase>()
        .emits::<PurchaseRecorded>()
        .rejects(CustomerError::AlreadyRecorded, 409, "The order is already on the record.")
        .decide_with_ctx(|customer, input, ctx| {
            if customer.orders.contains(&input.order_id) {
                return Err(CustomerError::AlreadyRecorded);
            }
            Ok(PurchaseRecorded {
                order_id: input.order_id.clone(),
                name: input.name.clone(),
                email: input.email.clone(),
                city: input.city.clone(),
                total_cents: input.total_cents,
                at_ms: ctx.now_ms,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("The first purchase creates the record")
                    .when(purchase("ord_1"))
                    .then("command emits PurchaseRecorded")
                    .and("state has known true")
                    .and("state has spent_cents 6499"),
                scenario("Crediting the same order twice is rejected")
                    .given_events([recorded("ord_1")])
                    .when(purchase("ord_1"))
                    .then("command is rejected with already_recorded"),
            ]
        })
}

fn add_note() -> Command<Customer, AddNote> {
    command::<Customer>("AddNote")
        .summary("Add a note")
        .description("Keeps a note on the record, signed by the actor.")
        .input::<AddNote>()
        .emits::<NoteAdded>()
        .rejects(
            CustomerError::Unknown,
            404,
            "Notes go on customers who have bought.",
        )
        .rejects(
            CustomerError::InvalidNote,
            422,
            "Send 1 to 2000 characters.",
        )
        .rejects(
            CustomerError::Forbidden,
            403,
            "Only admin, ops or support can write a note.",
        )
        .decide_with_ctx(|customer, input, ctx| {
            if !access::permits(ctx, &["admin", "ops", "support"]) {
                return Err(CustomerError::Forbidden);
            }
            if !customer.known {
                return Err(CustomerError::Unknown);
            }
            let body = input.body.trim();
            if body.is_empty() || body.chars().count() > MAX_NOTE {
                return Err(CustomerError::InvalidNote);
            }
            Ok(NoteAdded {
                body: body.to_owned(),
                author: ctx.actor.clone().unwrap_or_else(|| "Store admin".into()),
                at_ms: ctx.now_ms,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Add a note, signed by the actor")
                    .given_events([recorded("ord_1")])
                    .as_tenant("support")
                    .as_actor("Sam")
                    .when(AddNote {
                        body: " Prefers grain-free. ".into(),
                    })
                    .then("command emits NoteAdded")
                    .and(r#"event has body "Prefers grain-free.""#)
                    .and(r#"event has author "Sam""#),
                scenario("A shopper cannot write a staff note")
                    .given_events([recorded("ord_1")])
                    .as_tenant("customer")
                    .when(AddNote {
                        body: "Hello".into(),
                    })
                    .then("command is rejected with forbidden"),
                scenario("A note on an unknown customer is rejected")
                    .as_tenant("admin")
                    .when(AddNote {
                        body: "Hello".into(),
                    })
                    .then("command is rejected with unknown"),
                scenario("A blank note is rejected")
                    .given_events([recorded("ord_1")])
                    .as_tenant("ops")
                    .when(AddNote { body: "   ".into() })
                    .then("command is rejected with invalid_note"),
            ]
        })
}

fn clean_name(name: &str) -> Result<String, CustomerError> {
    let name = name.trim();
    if name.is_empty() {
        Err(CustomerError::MissingName)
    } else {
        Ok(name.to_owned())
    }
}

fn clean_email(email: &str) -> Result<String, CustomerError> {
    let email = email.trim();
    if is_email(email) {
        Ok(email.to_owned())
    } else {
        Err(CustomerError::InvalidEmail)
    }
}

fn register() -> Command<Customer, Register> {
    command::<Customer>("Register")
        .summary("Create an account")
        .description("Records the name and email. The password hash is stored beside the event log, never on it.")
        .input::<Register>()
        .emits::<Registered>()
        .rejects(CustomerError::AlreadyRegistered, 409, "This customer already has an account.")
        .rejects(CustomerError::MissingName, 422, "Send a name.")
        .rejects(CustomerError::InvalidEmail, 422, "Send an email address.")
        .decide_with_ctx(|customer, input, ctx| {
            if customer.registered {
                return Err(CustomerError::AlreadyRegistered);
            }
            Ok(Registered { name: clean_name(&input.name)?, email: clean_email(&input.email)?, at_ms: ctx.now_ms })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Sign up")
                    .at(10)
                    .when(Register { name: " Maya Chen ".into(), email: "maya@example.com".into() })
                    .then("command emits Registered")
                    .and(r#"event has name "Maya Chen""#)
                    .and("state has registered true"),
                scenario("Signing up twice is rejected")
                    .given_events([Registered { name: "Maya Chen".into(), email: "maya@example.com".into(), at_ms: 1 }.into()])
                    .when(Register { name: "Maya Chen".into(), email: "maya@example.com".into() })
                    .then("command is rejected with already_registered"),
                scenario("A blank name is rejected")
                    .when(Register { name: " ".into(), email: "maya@example.com".into() })
                    .then("command is rejected with missing_name"),
                scenario("A bad email is rejected")
                    .when(Register { name: "Maya".into(), email: "maya".into() })
                    .then("command is rejected with invalid_email"),
            ]
        })
}

fn update_profile() -> Command<Customer, UpdateProfile> {
    command::<Customer>("UpdateProfile")
        .summary("Update the profile")
        .description("Changes the name, email and phone on an account.")
        .input::<UpdateProfile>()
        .emits::<ProfileUpdated>()
        .rejects(CustomerError::NotRegistered, 409, "Sign up first.")
        .rejects(CustomerError::MissingName, 422, "Send a name.")
        .rejects(CustomerError::InvalidEmail, 422, "Send an email address.")
        .decide(|customer, input| {
            if !customer.registered {
                return Err(CustomerError::NotRegistered);
            }
            Ok(ProfileUpdated {
                name: clean_name(&input.name)?,
                email: clean_email(&input.email)?,
                phone: input.phone.trim().to_owned(),
            })
        })
        .behaviors(|scenario| {
            let signed = Registered {
                name: "Maya Chen".into(),
                email: "maya@example.com".into(),
                at_ms: 1,
            };
            vec![
                scenario("Update the profile")
                    .given_events([signed.clone().into()])
                    .when(UpdateProfile {
                        name: "Maya C.".into(),
                        email: "maya@example.com".into(),
                        phone: "604-555-0100".into(),
                    })
                    .then("command emits ProfileUpdated")
                    .and(r#"state has phone "604-555-0100""#),
                scenario("Updating before sign-up is rejected")
                    .when(UpdateProfile {
                        name: "Maya".into(),
                        email: "maya@example.com".into(),
                        phone: String::new(),
                    })
                    .then("command is rejected with not_registered"),
                scenario("Updating without a name is rejected")
                    .given_events([signed.clone().into()])
                    .when(UpdateProfile {
                        name: " ".into(),
                        email: "maya@example.com".into(),
                        phone: String::new(),
                    })
                    .then("command is rejected with missing_name"),
                scenario("Updating to a bad email is rejected")
                    .given_events([signed.into()])
                    .when(UpdateProfile {
                        name: "Maya".into(),
                        email: "nope".into(),
                        phone: String::new(),
                    })
                    .then("command is rejected with invalid_email"),
            ]
        })
}

fn address_input(default: bool) -> SaveAddress {
    SaveAddress {
        id: "addr_1".into(),
        label: "Home".into(),
        line: "1 Main St".into(),
        city: "Vancouver".into(),
        postal_code: "v5k0a1".into(),
        default,
    }
}

fn save_address() -> Command<Customer, SaveAddress> {
    command::<Customer>("SaveAddress")
        .summary("Save an address")
        .description("Adds an address, or replaces the one with the same id. The first address is the default.")
        .input::<SaveAddress>()
        .emits::<AddressSaved>()
        .rejects(CustomerError::NotRegistered, 409, "Sign up first.")
        .rejects(CustomerError::InvalidAddress, 422, "Send a street, city and postal code.")
        .rejects(CustomerError::TooManyAddresses, 422, "Remove one first. The limit is 5.")
        .decide(|customer, input| {
            if !customer.registered {
                return Err(CustomerError::NotRegistered);
            }
            let postal = postal_code(&input.postal_code).ok_or(CustomerError::InvalidAddress)?;
            if input.line.trim().is_empty() || input.city.trim().is_empty() {
                return Err(CustomerError::InvalidAddress);
            }
            let replacing = customer.addresses.iter().any(|a| a.id == input.id);
            if !replacing && customer.addresses.len() >= MAX_ADDRESSES {
                return Err(CustomerError::TooManyAddresses);
            }
            let default = input.default || customer.addresses.is_empty() || (replacing && customer.addresses.len() == 1);
            Ok(AddressSaved { address: Address { id: input.id.clone(), label: input.label.trim().to_owned(), line: input.line.trim().to_owned(), city: input.city.trim().to_owned(), postal_code: postal, default } })
        })
        .behaviors(|scenario| {
            let signed = Registered { name: "Maya Chen".into(), email: "maya@example.com".into(), at_ms: 1 };
            vec![
                scenario("The first address is the default")
                    .given_events([signed.clone().into()])
                    .when(address_input(false))
                    .then("command emits AddressSaved")
                    .and(r#"event has address.postal_code "V5K 0A1""#)
                    .and("state has addresses.0.default true"),
                scenario("Saving before sign-up is rejected")
                    .when(address_input(true))
                    .then("command is rejected with not_registered"),
                scenario("A bad postal code is rejected")
                    .given_events([signed.clone().into()])
                    .when(SaveAddress { postal_code: "12345".into(), ..address_input(true) })
                    .then("command is rejected with invalid_address"),
                scenario("A sixth address is rejected")
                    .given_events({
                        let mut events = vec![signed.into()];
                        for n in 1..=5 {
                            events.push(AddressSaved { address: Address { id: format!("addr_{n}"), label: "Home".into(), line: "1 Main St".into(), city: "Vancouver".into(), postal_code: "V5K 0A1".into(), default: n == 1 } }.into());
                        }
                        events
                    })
                    .when(SaveAddress { id: "addr_6".into(), ..address_input(false) })
                    .then("command is rejected with too_many_addresses"),
            ]
        })
}

fn remove_address() -> Command<Customer, RemoveAddress> {
    command::<Customer>("RemoveAddress")
        .summary("Remove an address")
        .description(
            "Removes one saved address. If it was the default, the next one becomes the default.",
        )
        .input::<RemoveAddress>()
        .emits::<AddressRemoved>()
        .rejects(CustomerError::NotRegistered, 409, "Sign up first.")
        .rejects(
            CustomerError::NoSuchAddress,
            404,
            "That address is not saved.",
        )
        .decide(|customer, input| {
            if !customer.registered {
                return Err(CustomerError::NotRegistered);
            }
            if !customer.addresses.iter().any(|a| a.id == input.id) {
                return Err(CustomerError::NoSuchAddress);
            }
            Ok(AddressRemoved {
                address_id: input.id.clone(),
            })
        })
        .behaviors(|scenario| {
            let signed = Registered {
                name: "Maya Chen".into(),
                email: "maya@example.com".into(),
                at_ms: 1,
            };
            let saved = AddressSaved {
                address: Address {
                    id: "addr_1".into(),
                    label: "Home".into(),
                    line: "1 Main St".into(),
                    city: "Vancouver".into(),
                    postal_code: "V5K 0A1".into(),
                    default: true,
                },
            };
            vec![
                scenario("Remove an address")
                    .given_events([signed.into(), saved.into()])
                    .when(RemoveAddress {
                        id: "addr_1".into(),
                    })
                    .then("command emits AddressRemoved"),
                scenario("Removing a missing address is rejected")
                    .given_events([Registered {
                        name: "Maya Chen".into(),
                        email: "maya@example.com".into(),
                        at_ms: 1,
                    }
                    .into()])
                    .when(RemoveAddress {
                        id: "addr_9".into(),
                    })
                    .then("command is rejected with no_such_address"),
                scenario("Removing before sign-up is rejected")
                    .when(RemoveAddress {
                        id: "addr_1".into(),
                    })
                    .then("command is rejected with not_registered"),
            ]
        })
}

/// The customer block.
pub fn customer() -> AggregateBlock<Customer> {
    aggregate::<Customer>()
        .doc("A customer: purchases credited at payment, and the shop's notes.")
        .evolve(|customer, event| match event {
            CustomerEvent::PurchaseRecorded(e) => {
                customer.known = true;
                if customer.name.is_empty() {
                    customer.name.clone_from(&e.name);
                }
                if customer.email.is_empty() {
                    customer.email.clone_from(&e.email);
                }
                customer.orders.insert(e.order_id.clone());
                customer.spent_cents = customer.spent_cents.saturating_add(e.total_cents);
            }
            CustomerEvent::Registered(e) => {
                customer.registered = true;
                customer.name.clone_from(&e.name);
                customer.email.clone_from(&e.email);
            }
            CustomerEvent::ProfileUpdated(e) => {
                customer.name.clone_from(&e.name);
                customer.email.clone_from(&e.email);
                customer.phone.clone_from(&e.phone);
            }
            CustomerEvent::AddressSaved(e) => {
                if e.address.default {
                    for address in &mut customer.addresses {
                        address.default = false;
                    }
                }
                if let Some(existing) = customer.addresses.iter_mut().find(|a| a.id == e.address.id)
                {
                    *existing = e.address.clone();
                } else {
                    customer.addresses.push(e.address.clone());
                }
                if !customer.addresses.iter().any(|a| a.default) {
                    if let Some(first) = customer.addresses.first_mut() {
                        first.default = true;
                    }
                }
            }
            CustomerEvent::AddressRemoved(e) => {
                customer.addresses.retain(|a| a.id != e.address_id);
                if !customer.addresses.iter().any(|a| a.default) {
                    if let Some(first) = customer.addresses.first_mut() {
                        first.default = true;
                    }
                }
            }
            CustomerEvent::NoteAdded(_) => customer.notes += 1,
        })
        .command(record_purchase())
        .command(register())
        .command(update_profile())
        .command(save_address())
        .command(remove_address())
        .command(add_note())
}

triad_core::bind_aggregate!(Customer, CustomerCommand, customer);
