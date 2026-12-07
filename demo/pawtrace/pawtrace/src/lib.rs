//! Pawtrace: a pet shop and its back office, as a pure domain.

pub mod access;
pub mod cart;
pub mod customer;
pub mod follow_up;
pub mod order;
pub mod payment;
pub mod processes;
pub mod product;
pub mod purchase_order;
pub mod queries;
pub mod shared;
pub mod staff;
pub mod supplier;
pub mod views;

pub use shared::{Category, Delivery, Line};

use triad_core::{App, Persistence};

/// The application: every aggregate, projection, query and process.
#[must_use]
pub fn app() -> App {
    let app = App::new("pawtrace")
        .runner("cargo run -q -p pawtrace-triad --")
        .aggregate::<product::Product>(Persistence::EventSourced)
        .aggregate::<cart::Cart>(Persistence::EventSourced)
        .aggregate::<order::Order>(Persistence::EventSourced)
        .aggregate::<payment::Payment>(Persistence::EventSourced)
        .aggregate::<customer::Customer>(Persistence::EventSourced)
        .aggregate::<follow_up::FollowUp>(Persistence::EventSourced)
        .aggregate::<staff::Staff>(Persistence::EventSourced)
        .aggregate::<supplier::Supplier>(Persistence::EventSourced)
        .aggregate::<purchase_order::PurchaseOrder>(Persistence::EventSourced)
        .projection_block(views::catalog_view())
        .projection_block(views::product_history_view())
        .projection_block(views::order_view())
        .projection_block(views::customer_view())
        .projection_block(views::follow_up_view())
        .projection_block(views::supplier_view())
        .projection_block(views::purchase_order_view())
        .projection_block(views::funnel_view());
    let app = queries::all().into_iter().fold(app, App::query);
    processes::all().into_iter().fold(app, App::process)
}
