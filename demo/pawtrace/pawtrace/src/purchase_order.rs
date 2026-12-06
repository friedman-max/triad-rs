//! `PurchaseOrder`: stock bought from a supplier. One product per order, the way the reorder
//! queue raises them. Receiving it restocks the product (the restock process).

use thiserror::Error;
use triad_core::blocks::{Aggregate, AggregateBlock, Command, aggregate, command};
use triad_core::prelude::*;

use crate::access;

/// Where a purchase order is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum PoStatus {
    /// Not drafted.
    #[default]
    New,
    /// Drafted, not sent.
    Draft,
    /// Sent to the supplier.
    Submitted,
    /// Arrived and counted.
    Received,
    /// Called off.
    Cancelled,
}

impl PoStatus {
    /// Words for a badge.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            PoStatus::New => "New",
            PoStatus::Draft => "Draft",
            PoStatus::Submitted => "Submitted",
            PoStatus::Received => "Received",
            PoStatus::Cancelled => "Cancelled",
        }
    }
}

/// A purchase order.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PurchaseOrder {
    /// Where it is.
    pub status: PoStatus,
    /// Product.
    pub sku: String,
    /// Units.
    pub qty: u32,
}

/// Errors from [`PurchaseOrder`].
#[derive(Clone, Debug, PartialEq, Eq, Error, Serialize, JsonSchema)]
pub enum PurchaseOrderError {
    /// Drafting a purchase order that exists.
    #[error("this purchase order already exists")]
    AlreadyDrafted,
    /// Units of zero or over 10,000, or a cost of zero.
    #[error("order 1 to 10,000 units at a cost above zero")]
    InvalidLine,
    /// The step does not fit where the order is.
    #[error("the purchase order cannot do that now")]
    WrongStatus,
    /// The caller's role cannot purchase.
    #[error("your role cannot do that")]
    Forbidden,
}

impl DomainError for PurchaseOrderError {
    fn code(&self) -> &'static str {
        match self {
            Self::AlreadyDrafted => "purchase_order.already_drafted",
            Self::InvalidLine => "purchase_order.invalid_line",
            Self::WrongStatus => "purchase_order.wrong_status",
            Self::Forbidden => "purchase_order.forbidden",
        }
    }
}

fn purchasing(ctx: &Ctx) -> Result<(), PurchaseOrderError> {
    if access::permits(ctx, &["admin", "ops"]) {
        Ok(())
    } else {
        Err(PurchaseOrderError::Forbidden)
    }
}

/// A purchase order was drafted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Drafted {
    /// Supplier.
    pub supplier_id: String,
    /// Product.
    pub sku: String,
    /// Units.
    pub qty: u32,
    /// Cost per unit, in cents.
    pub unit_cost_cents: u64,
    /// When.
    pub at_ms: i64,
}

/// Sent to the supplier.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Submitted {
    /// When.
    pub at_ms: i64,
}

/// Arrived and counted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Received {
    /// Product to restock.
    pub sku: String,
    /// Units.
    pub qty: u32,
    /// When.
    pub at_ms: i64,
}

/// Called off.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PoCancelled {
    /// Why.
    pub reason: String,
}

triad_core::events! {
    /// Events of [`PurchaseOrder`].
    pub enum PurchaseOrderEvent for PurchaseOrder {
        /// Drafted.
        Drafted,
        /// Sent to the supplier.
        Submitted,
        /// Arrived and counted.
        Received,
        /// Called off.
        PoCancelled,
    }
}

/// Draft a purchase order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Draft {
    /// Supplier.
    pub supplier_id: String,
    /// Product.
    pub sku: String,
    /// Units.
    pub qty: u32,
    /// Cost per unit, in cents.
    pub unit_cost_cents: u64,
}

/// Send it to the supplier.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Submit {}

/// Record that it arrived.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Receive {}

/// Call it off.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CancelPo {
    /// Why.
    pub reason: String,
}

triad_core::commands! {
    /// Commands of [`PurchaseOrder`].
    pub enum PurchaseOrderCommand for PurchaseOrder {
        /// Draft a purchase order.
        Draft,
        /// Send it to the supplier.
        Submit,
        /// Record that it arrived.
        Receive,
        /// Call it off.
        CancelPo,
    }
}

impl Aggregate for PurchaseOrder {
    const NAME: &'static str = "PurchaseOrder";
    type Id = String;
    type Event = PurchaseOrderEvent;
    type Error = PurchaseOrderError;

    fn initial() -> Self {
        Self::default()
    }
}

fn draft_input() -> Draft {
    Draft {
        supplier_id: "sup-northwood".into(),
        sku: "DOG-1".into(),
        qty: 24,
        unit_cost_cents: 3_900,
    }
}

fn drafted() -> PurchaseOrderEvent {
    let d = draft_input();
    Drafted {
        supplier_id: d.supplier_id,
        sku: d.sku,
        qty: d.qty,
        unit_cost_cents: d.unit_cost_cents,
        at_ms: 1,
    }
    .into()
}

fn submitted() -> PurchaseOrderEvent {
    Submitted { at_ms: 2 }.into()
}

fn draft() -> Command<PurchaseOrder, Draft> {
    command::<PurchaseOrder>("Draft")
        .summary("Draft a purchase order")
        .description("One product from one supplier, as the reorder queue suggests.")
        .input::<Draft>()
        .emits::<Drafted>()
        .rejects(PurchaseOrderError::AlreadyDrafted, 409, "Use a new id.")
        .rejects(
            PurchaseOrderError::InvalidLine,
            422,
            "Send 1 to 10000 units and a cost above zero.",
        )
        .rejects(
            PurchaseOrderError::Forbidden,
            403,
            "Only admin or ops can purchase.",
        )
        .decide_with_ctx(|po, input, ctx| {
            purchasing(ctx)?;
            if po.status != PoStatus::New {
                return Err(PurchaseOrderError::AlreadyDrafted);
            }
            if input.qty == 0 || input.qty > 10_000 || input.unit_cost_cents == 0 {
                return Err(PurchaseOrderError::InvalidLine);
            }
            Ok(Drafted {
                supplier_id: input.supplier_id.clone(),
                sku: input.sku.clone(),
                qty: input.qty,
                unit_cost_cents: input.unit_cost_cents,
                at_ms: ctx.now_ms,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("An admin drafts a purchase order")
                    .as_tenant("admin")
                    .as_actor("Sam Rivera")
                    .when(draft_input())
                    .then("command emits Drafted")
                    .and(r#"state has status "Draft""#),
                scenario("Support cannot draft a purchase order")
                    .as_tenant("support")
                    .as_actor("Jules Park")
                    .when(draft_input())
                    .then("command is rejected with forbidden"),
                scenario("Drafting twice is rejected")
                    .given_events([drafted()])
                    .as_tenant("ops")
                    .when(draft_input())
                    .then("command is rejected with already_drafted"),
                scenario("Ordering zero units is rejected")
                    .as_tenant("admin")
                    .when(Draft {
                        qty: 0,
                        ..draft_input()
                    })
                    .then("command is rejected with invalid_line"),
            ]
        })
}

fn submit() -> Command<PurchaseOrder, Submit> {
    command::<PurchaseOrder>("Submit")
        .summary("Submit")
        .description("Sends a draft to the supplier.")
        .input::<Submit>()
        .emits::<Submitted>()
        .rejects(
            PurchaseOrderError::WrongStatus,
            409,
            "Only a draft is submitted.",
        )
        .rejects(
            PurchaseOrderError::Forbidden,
            403,
            "Only admin or ops can purchase.",
        )
        .decide_with_ctx(|po, _input, ctx| {
            purchasing(ctx)?;
            if po.status != PoStatus::Draft {
                return Err(PurchaseOrderError::WrongStatus);
            }
            Ok(Submitted { at_ms: ctx.now_ms })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Submit a draft")
                    .given_events([drafted()])
                    .as_tenant("ops")
                    .when(Submit {})
                    .then("command emits Submitted")
                    .and(r#"state has status "Submitted""#),
                scenario("Submitting twice is rejected")
                    .given_events([drafted(), submitted()])
                    .as_tenant("admin")
                    .when(Submit {})
                    .then("command is rejected with wrong_status"),
                scenario("Support cannot submit a purchase order")
                    .given_events([drafted()])
                    .as_tenant("support")
                    .when(Submit {})
                    .then("command is rejected with forbidden"),
            ]
        })
}

fn receive() -> Command<PurchaseOrder, Receive> {
    command::<PurchaseOrder>("Receive")
        .summary("Receive")
        .description("The goods arrived; the product is restocked.")
        .input::<Receive>()
        .emits::<Received>()
        .rejects(
            PurchaseOrderError::WrongStatus,
            409,
            "Only a submitted order is received.",
        )
        .rejects(
            PurchaseOrderError::Forbidden,
            403,
            "Only admin or ops can purchase.",
        )
        // region: tour-receive
        .decide_with_ctx(|po, _input, ctx| {
            purchasing(ctx)?;
            if po.status != PoStatus::Submitted {
                return Err(PurchaseOrderError::WrongStatus);
            }
            Ok(Received {
                sku: po.sku.clone(),
                qty: po.qty,
                at_ms: ctx.now_ms,
            })
        })
        // endregion
        .behaviors(|scenario| {
            vec![
                scenario("Receive a submitted order")
                    .given_events([drafted(), submitted()])
                    .as_tenant("ops")
                    .when(Receive {})
                    .then("command emits Received")
                    .and("event has qty 24")
                    .and(r#"state has status "Received""#),
                scenario("Receiving a draft is rejected")
                    .given_events([drafted()])
                    .as_tenant("admin")
                    .when(Receive {})
                    .then("command is rejected with wrong_status"),
                scenario("Support cannot receive a purchase order")
                    .given_events([drafted(), submitted()])
                    .as_tenant("support")
                    .when(Receive {})
                    .then("command is rejected with forbidden"),
            ]
        })
}

fn cancel() -> Command<PurchaseOrder, CancelPo> {
    command::<PurchaseOrder>("CancelPo")
        .summary("Cancel")
        .description("Calls off an order that has not arrived.")
        .input::<CancelPo>()
        .emits::<PoCancelled>()
        .rejects(
            PurchaseOrderError::WrongStatus,
            409,
            "A received or cancelled order cannot be cancelled.",
        )
        .rejects(
            PurchaseOrderError::Forbidden,
            403,
            "Only admin or ops can purchase.",
        )
        .decide_with_ctx(|po, input, ctx| {
            purchasing(ctx)?;
            if !matches!(po.status, PoStatus::Draft | PoStatus::Submitted) {
                return Err(PurchaseOrderError::WrongStatus);
            }
            Ok(PoCancelled {
                reason: input.reason.trim().to_owned(),
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Cancel a draft")
                    .given_events([drafted()])
                    .as_tenant("admin")
                    .when(CancelPo {
                        reason: "Ordered elsewhere".into(),
                    })
                    .then("command emits PoCancelled")
                    .and(r#"state has status "Cancelled""#),
                scenario("Cancelling an order that never existed is rejected")
                    .as_tenant("ops")
                    .when(CancelPo { reason: "x".into() })
                    .then("command is rejected with wrong_status"),
                scenario("Support cannot cancel a purchase order")
                    .given_events([drafted()])
                    .as_tenant("support")
                    .when(CancelPo {
                        reason: "no".into(),
                    })
                    .then("command is rejected with forbidden"),
            ]
        })
}

/// The purchase order block.
pub fn purchase_order() -> AggregateBlock<PurchaseOrder> {
    aggregate::<PurchaseOrder>()
        .doc("A purchase order: drafted, submitted to a supplier, received into stock.")
        .evolve(|po, event| match event {
            PurchaseOrderEvent::Drafted(e) => {
                po.status = PoStatus::Draft;
                po.sku.clone_from(&e.sku);
                po.qty = e.qty;
            }
            PurchaseOrderEvent::Submitted(_) => po.status = PoStatus::Submitted,
            PurchaseOrderEvent::Received(_) => po.status = PoStatus::Received,
            PurchaseOrderEvent::PoCancelled(_) => po.status = PoStatus::Cancelled,
        })
        .command(draft())
        .command(submit())
        .command(receive())
        .command(cancel())
}

triad_core::bind_aggregate!(PurchaseOrder, PurchaseOrderCommand, purchase_order);
