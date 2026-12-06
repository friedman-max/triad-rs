//! Who may do what. The web adapter verifies the session cookie and then sets these headers;
//! the client cannot, because that adapter strips any copy the request arrived with.
//!
//! Staff role travels in [`triad_core::Ctx::tenant`]: `admin`, `ops`, `support`, or `process`
//! for a command the process driver sent.

use triad_core::Ctx;
use triad_core::blocks::Problem;
use triad_core::query::HeaderView;

/// Signed-in shopper. Set only by the session layer.
pub const HDR_CUSTOMER: &str = "x-pawtrace-customer";
/// That shopper's cart.
pub const HDR_CART: &str = "x-pawtrace-cart";
/// Signed-in staff id.
pub const HDR_STAFF: &str = "x-pawtrace-staff";
/// Staff role: `admin`, `ops` or `support`.
pub const HDR_ROLE: &str = "x-pawtrace-role";
/// Display name for the audit trail.
pub const HDR_NAME: &str = "x-pawtrace-name";

/// A back-office role.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Prices, suppliers, roles, and everything else.
    Admin,
    /// Inventory, purchase orders, shipping and delivery.
    Ops,
    /// Customers, notes, follow-ups and order lookup.
    Support,
}

impl Role {
    /// Parse the header value.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "admin" => Some(Self::Admin),
            "ops" => Some(Self::Ops),
            "support" => Some(Self::Support),
            _ => None,
        }
    }

    /// The header value.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::Ops => "ops",
            Self::Support => "support",
        }
    }

    /// Orders, customers and follow-ups.
    #[must_use]
    pub fn sees_customers(self) -> bool {
        matches!(self, Self::Admin | Self::Ops | Self::Support)
    }

    /// Inventory and purchase orders.
    #[must_use]
    pub fn sees_stock(self) -> bool {
        matches!(self, Self::Admin | Self::Ops)
    }

    /// Prices, suppliers and role changes.
    #[must_use]
    pub fn manages(self) -> bool {
        matches!(self, Self::Admin)
    }
}

/// The staff role on the request, if the session layer set one.
#[must_use]
pub fn role(headers: &HeaderView) -> Option<Role> {
    headers.get(HDR_ROLE).and_then(Role::parse)
}

/// The shopper id, if the session layer set one.
#[must_use]
pub fn customer(headers: &HeaderView) -> Option<&str> {
    headers.get(HDR_CUSTOMER).filter(|id| !id.is_empty())
}

/// True when `ctx.tenant` is one of `allowed` (`admin`, `ops`, `support`, `process`).
#[must_use]
pub fn permits(ctx: &Ctx, allowed: &[&str]) -> bool {
    ctx.tenant
        .as_deref()
        .is_some_and(|role| allowed.contains(&role))
}

/// 401.
#[must_use]
pub fn sign_in() -> Problem {
    Problem::unauthorized("Sign in to see this.")
}

/// 403.
#[must_use]
pub fn forbidden(detail: &str) -> Problem {
    Problem::new(403, detail)
}

/// Any signed-in staff member.
pub fn require_staff(headers: &HeaderView) -> Result<Role, Problem> {
    match role(headers) {
        Some(role) if headers.get(HDR_STAFF).is_some() => Ok(role),
        _ => Err(sign_in()),
    }
}

/// Staff whose role is in `allowed`.
pub fn require_role(headers: &HeaderView, allowed: &[Role]) -> Result<Role, Problem> {
    let role = require_staff(headers)?;
    if allowed.contains(&role) {
        Ok(role)
    } else {
        Err(forbidden("Your role cannot do that."))
    }
}
