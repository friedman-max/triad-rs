//! `Staff`: a back-office account. The password hash is not here. It lives in the web
//! adapter's credential store, so it can be rotated or erased and never lands on the event log.

use thiserror::Error;
use triad_core::blocks::{Aggregate, AggregateBlock, Command, aggregate, command};
use triad_core::prelude::*;

use crate::access;

/// A staff account.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Staff {
    /// Hired and not removed.
    pub active: bool,
    /// Name shown on the audit trail.
    pub name: String,
    /// Login email.
    pub email: String,
    /// `admin`, `ops` or `support`.
    pub role: String,
}

/// Errors from [`Staff`].
#[derive(Clone, Debug, PartialEq, Eq, Error, Serialize, JsonSchema)]
pub enum StaffError {
    /// Hiring twice.
    #[error("this person is already on staff")]
    AlreadyHired,
    /// A command before hire.
    #[error("no staff account with that id")]
    NotHired,
    /// Not admin, ops or support.
    #[error("role must be admin, ops or support")]
    InvalidRole,
    /// The caller's role cannot do this.
    #[error("your role cannot do that")]
    Forbidden,
}

impl DomainError for StaffError {
    fn code(&self) -> &'static str {
        match self {
            Self::AlreadyHired => "staff.already_hired",
            Self::NotHired => "staff.not_hired",
            Self::InvalidRole => "staff.invalid_role",
            Self::Forbidden => "staff.forbidden",
        }
    }
}

/// Someone was hired.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Hired {
    /// Name.
    pub name: String,
    /// Email.
    pub email: String,
    /// Role.
    pub role: String,
    /// When.
    pub at_ms: i64,
}

/// An admin changed a role.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RoleChanged {
    /// New role.
    pub role: String,
    /// Previous role.
    pub previous: String,
    /// When.
    pub at_ms: i64,
}

triad_core::events! {
    /// Events of [`Staff`].
    pub enum StaffEvent for Staff {
        /// Someone was hired.
        Hired,
        /// An admin changed a role.
        RoleChanged,
    }
}

/// Hire someone. The web adapter stores the password hash beside this, not in the event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Hire {
    /// Name.
    pub name: String,
    /// Email.
    pub email: String,
    /// `admin`, `ops` or `support`.
    pub role: String,
}

/// Change a role. Only an admin may.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChangeRole {
    /// New role.
    pub role: String,
}

triad_core::commands! {
    /// Commands of [`Staff`].
    pub enum StaffCommand for Staff {
        /// Hire someone.
        Hire,
        /// Change a role.
        ChangeRole,
    }
}

impl Aggregate for Staff {
    const NAME: &'static str = "Staff";
    type Id = String;
    type Event = StaffEvent;
    type Error = StaffError;

    fn initial() -> Self {
        Self::default()
    }
}

fn known_role(role: &str) -> Result<(), StaffError> {
    if access::Role::parse(role).is_some() {
        Ok(())
    } else {
        Err(StaffError::InvalidRole)
    }
}

fn hire() -> Command<Staff, Hire> {
    command::<Staff>("Hire")
        .summary("Hire a staff member")
        .description("Creates a back-office account. The password is stored beside the event log, not on it.")
        .input::<Hire>()
        .emits::<Hired>()
        .rejects(StaffError::AlreadyHired, 409, "Use a new id.")
        .rejects(StaffError::InvalidRole, 422, "Send admin, ops or support.")
        .decide_with_ctx(|staff, input, ctx| {
            if staff.active {
                return Err(StaffError::AlreadyHired);
            }
            known_role(&input.role)?;
            Ok(Hired {
                name: input.name.trim().to_owned(),
                email: input.email.trim().to_owned(),
                role: input.role.clone(),
                at_ms: ctx.now_ms,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Hire an admin")
                    .when(Hire { name: "Sam Rivera".into(), email: "sam@pawtrace.demo".into(), role: "admin".into() })
                    .then("command emits Hired")
                    .and("state has active true")
                    .and(r#"state has role "admin""#),
                scenario("Hiring twice is rejected")
                    .given_events([Hired { name: "Sam Rivera".into(), email: "sam@pawtrace.demo".into(), role: "admin".into(), at_ms: 1 }.into()])
                    .when(Hire { name: "Sam Rivera".into(), email: "sam@pawtrace.demo".into(), role: "admin".into() })
                    .then("command is rejected with already_hired"),
                scenario("An unknown role is rejected")
                    .when(Hire { name: "Sam Rivera".into(), email: "sam@pawtrace.demo".into(), role: "owner".into() })
                    .then("command is rejected with invalid_role"),
            ]
        })
}

fn change_role() -> Command<Staff, ChangeRole> {
    command::<Staff>("ChangeRole")
        .summary("Change a staff role")
        .description("An admin changes another person's role. Support and ops cannot.")
        .input::<ChangeRole>()
        .emits::<RoleChanged>()
        .rejects(StaffError::NotHired, 404, "Hire them first.")
        .rejects(StaffError::InvalidRole, 422, "Send admin, ops or support.")
        .rejects(
            StaffError::Forbidden,
            403,
            "Only an admin can change roles.",
        )
        .decide_with_ctx(|staff, input, ctx| {
            if !access::permits(ctx, &["admin"]) {
                return Err(StaffError::Forbidden);
            }
            if !staff.active {
                return Err(StaffError::NotHired);
            }
            known_role(&input.role)?;
            Ok(RoleChanged {
                role: input.role.clone(),
                previous: staff.role.clone(),
                at_ms: ctx.now_ms,
            })
        })
        .behaviors(|scenario| {
            let hired = Hired {
                name: "Jules Park".into(),
                email: "jules@pawtrace.demo".into(),
                role: "support".into(),
                at_ms: 1,
            };
            vec![
                scenario("An admin promotes support to ops")
                    .given_events([hired.clone().into()])
                    .as_tenant("admin")
                    .as_actor("Sam Rivera")
                    .when(ChangeRole { role: "ops".into() })
                    .then("command emits RoleChanged")
                    .and(r#"state has role "ops""#),
                scenario("Support cannot change a role")
                    .given_events([hired.into()])
                    .as_tenant("support")
                    .as_actor("Jules Park")
                    .when(ChangeRole {
                        role: "admin".into(),
                    })
                    .then("command is rejected with forbidden"),
                scenario("Changing a role that is not a role is rejected")
                    .given_events([Hired {
                        name: "Sam Rivera".into(),
                        email: "sam@pawtrace.demo".into(),
                        role: "admin".into(),
                        at_ms: 1,
                    }
                    .into()])
                    .as_tenant("admin")
                    .when(ChangeRole {
                        role: "owner".into(),
                    })
                    .then("command is rejected with invalid_role"),
                scenario("Changing the role of someone who was not hired is rejected")
                    .as_tenant("admin")
                    .when(ChangeRole { role: "ops".into() })
                    .then("command is rejected with not_hired"),
            ]
        })
}

/// The staff block.
pub fn staff() -> AggregateBlock<Staff> {
    aggregate::<Staff>()
        .doc("A back-office account: name, email and role. No password.")
        .evolve(|staff, event| match event {
            StaffEvent::Hired(e) => {
                staff.active = true;
                staff.name.clone_from(&e.name);
                staff.email.clone_from(&e.email);
                staff.role.clone_from(&e.role);
            }
            StaffEvent::RoleChanged(e) => staff.role.clone_from(&e.role),
        })
        .command(hire())
        .command(change_role())
}

triad_core::bind_aggregate!(Staff, StaffCommand, staff);
