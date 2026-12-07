//! The back office's command forms, one triad-web feature per aggregate. Each view is small:
//! the page around it reads the projections (most of them live), and the view holds the
//! forms and what the aggregate's own state says.
//!
//! | Feature | Base | Views | Commands |
//! |---|---|---|---|
//! | Order | [`ORDERS`] | `actions` | `Ship`, `Deliver` |
//! | Product | [`PRODUCTS`] | `price` | `ChangePrice` |
//! | Customer | [`CUSTOMERS`] | `note` | `AddNote` |
//! | FollowUp | [`FOLLOW_UPS`] | `card` | `Schedule` (outside), `Complete` |
//! | PurchaseOrder | [`PURCHASE_ORDERS`] | `card` | `Draft` (outside), `Submit`, `Receive`, `CancelPo` |
//! | Supplier | [`SUPPLIERS`] | `terms`, `created` | `Register` and `UpdateTerms` (outside) |
//!
//! "Outside" forms create a record, or need data the aggregate does not keep (the customer a
//! follow-up is for, a supplier's current email): the page renders them, prefilled from a
//! projection, next to a view of the record they act on, and asks for that view back.

use pawtrace::customer::Customer;
use pawtrace::follow_up::FollowUp;
use pawtrace::order::{Order, OrderStatus};
use pawtrace::product::Product;
use pawtrace::purchase_order::{PoStatus, PurchaseOrder};
use pawtrace::supplier::Supplier;
use triad_runtime::Store;
use triad_web::maud::{Markup, PreEscaped, html};
use triad_web::{CommandForm, Feature, View, WebApp, busy};

use crate::components::Tone;
use crate::components::alert::{AlertProps, alert};
use crate::components::button::{ButtonProps, ButtonVariant, button};
use crate::components::form_field::{FormFieldProps, field_with, form_field};
use crate::components::input::InputKind;
use crate::components::select::{Choice, SelectProps, select};
use crate::components::{Size, badge};
use crate::format::{iso_day, money, plural};

/// Order actions.
pub const ORDERS: &str = "/admin/forms/orders";
/// Product price.
pub const PRODUCTS: &str = "/admin/forms/products";
/// Stock commands for admin and ops.
pub const STOCK: &str = "/admin/forms/stock";
/// Customer notes.
pub const CUSTOMERS: &str = "/admin/forms/customers";
/// Follow-ups.
pub const FOLLOW_UPS: &str = "/admin/forms/follow-ups";
/// Purchase orders.
pub const PURCHASE_ORDERS: &str = "/admin/forms/purchase-orders";
/// Suppliers.
pub const SUPPLIERS: &str = "/admin/forms/suppliers";

/// The carriers an order can ship with.
pub const CARRIERS: [&str; 3] = ["Canada Post", "Purolator", "UPS"];

/// Mounts every back office feature.
pub fn features<S: Store + 'static>(web: WebApp<S>) -> WebApp<S> {
    web.feature(order_feature())
        .feature(product_feature())
        .feature(stock_feature())
        .feature(customer_feature())
        .feature(follow_up_feature())
        .feature(purchase_order_feature())
        .feature(supplier_feature())
}

/// A new id for a record a form is about to create: `{prefix}{8 hex}`, minted when the page
/// renders, so a double submit creates one record.
#[must_use]
pub fn fresh_id(prefix: &str) -> String {
    let simple = uuid::Uuid::now_v7().simple().to_string();
    format!("{prefix}{}", &simple[simple.len() - 8..])
}

/// After a create: a success line, a link, and a rule that hides the create form (whose id
/// is spent) until the page is loaded again.
fn created(form: &CommandForm, title: &str, link: Option<(&str, &str)>) -> Markup {
    html! {
        style { (PreEscaped(format!("#{} {{ display: none; }}", form.dom_id()))) }
        (alert(&AlertProps {
            title: title.into(),
            body: None,
            tone: Tone::Ok,
            action: link.map(|(label, href)| (label.to_owned(), href.to_owned())),
            ..AlertProps::default()
        }))
    }
}

fn submit(label: &str, form: &CommandForm, variant: ButtonVariant) -> Markup {
    button(
        &ButtonProps::new(label)
            .variant(variant)
            .size(Size::Sm)
            .busy(busy(form)),
    )
}

// ------------------------------------------------------------------- order

fn order_feature<S: Store + 'static>() -> Feature<Order, S> {
    let at = |status| Order {
        status,
        ..Order::default()
    };
    Feature::new(order_actions)
        .at(ORDERS)
        .authorize(crate::identity::staff_authorize(&["admin", "ops"]))
        .view("actions", order_actions)
        .example("paid", at(OrderStatus::Paid))
        .example("shipped", at(OrderStatus::Shipped))
        .example("delivered", at(OrderStatus::Delivered))
}

/// What can be done with an order now: ship it once paid, mark it delivered once shipped.
#[must_use]
pub fn order_actions(view: View<'_, Order>) -> Markup {
    match view.state.status {
        OrderStatus::Paid => {
            let form = CommandForm::new::<Order>(view.id, "Ship")
                .at(ORDERS)
                .view("actions");
            form.render(html! {
                div.inline-form {
                    (select(&SelectProps {
                        name: "carrier".into(),
                        label: "Carrier".into(),
                        choices: CARRIERS.iter().map(|c| Choice::new(*c, *c)).collect(),
                        selected: Some(CARRIERS[0].into()),
                        ..SelectProps::default()
                    }))
                    (submit("Mark shipped", &form, ButtonVariant::Primary))
                }
            })
        }
        OrderStatus::Shipped => {
            let form = CommandForm::new::<Order>(view.id, "Deliver")
                .at(ORDERS)
                .view("actions");
            form.render(html! {
                p.muted { "On its way. Mark it delivered when the carrier confirms." }
                (submit("Mark delivered", &form, ButtonVariant::Primary))
            })
        }
        OrderStatus::Placed => html! { p.muted { "Waiting for the card to be authorized." } },
        OrderStatus::Delivered => html! { p.muted { "Delivered. Nothing left to do." } },
        OrderStatus::Cancelled => {
            html! { p.muted { "Cancelled. The cart was reopened for the customer." } }
        }
        OrderStatus::New => html! { p.muted { "No such order." } },
    }
}

// ------------------------------------------------------------------- product

fn product_feature<S: Store + 'static>() -> Feature<Product, S> {
    let listed = Product {
        listed: true,
        name: "Trailhead Salmon Kibble, 12 kg".into(),
        price_cents: 6_400,
        ..Product::default()
    };
    Feature::new(price_view)
        .at(PRODUCTS)
        .authorize(crate::identity::staff_authorize(&["admin"]))
        .view("price", price_view)
        .view("listing", listing_view)
        .view("created", product_created)
        .map_id(|_, raw| {
            if pawtrace::product::valid_sku(raw) {
                Ok(raw.to_owned())
            } else {
                Err(triad_web::Denied::forbidden(
                    "Use a SKU of 3–32 capital letters, digits or dashes.",
                ))
            }
        })
        .example("SKU-TEST", listed)
        .example("SKU-NEW", Product::default())
}

/// The price, and a form to change it. The shopper types dollars; the form sends cents.
#[must_use]
pub fn price_view(view: View<'_, Product>) -> Markup {
    let product = view.state;
    if !product.listed || product.archived {
        return html! { p.muted { "Not listed." } };
    }
    let form = CommandForm::new::<Product>(view.id, "ChangePrice")
        .at(PRODUCTS)
        .view("price")
        .expect_version(view.version);
    // Dollars on the form, cents in `decide`. The conversion is `cents_from_dollars`, not arithmetic here.
    let dollars = pawtrace::shared::dollar_input(product.price_cents);
    let id = format!("price-{}", view.id);
    html! {
        p.price-now { span.muted { "Now " } strong { (money(product.price_cents)) } }
        (form.render(html! {
            div.inline-form {
                (field_with("New price ($)", &id, true, None, None, html! {
                    input.input id=(id) type="text" inputmode="decimal" required
                        autocomplete="off"
                        name="price"
                        value=(dollars);
                }))
                (submit("Change price", &form, ButtonVariant::Secondary))
            }
        }))
    }
}

/// Listing fields shared by the create and edit forms. The page supplies the supplier picker.
fn listing_fields(product: &Product) -> Markup {
    html! {
        (form_field(&FormFieldProps::new("Name", "name").value(&product.name).required()))
        (form_field(&FormFieldProps::new("Description", "description").value(&product.description).kind(InputKind::Multiline)))
        (select(&SelectProps {
            name: "category".into(), label: "Category".into(),
            choices: pawtrace::Category::ALL.iter().map(|c| Choice::new(format!("{c:?}"), c.label())).collect(),
            selected: Some(format!("{:?}", product.category)), ..SelectProps::default()
        }))
        label.field { span.field-label { "Usual supplier" }
            input.input name="supplier_id" list="product-suppliers" value=(product.supplier_id) required;
        }
        (form_field(&FormFieldProps::new("Static image paths", "images").value(product.images.join("\n")).kind(InputKind::Multiline)
            .hint("Up to six paths under /assets/products/, one per line. No uploads.")))
    }
}

/// Create a product at the SKU chosen on the preceding GET form.
#[must_use]
pub fn create_product_form(sku: &str) -> Markup {
    let form = CommandForm::new::<Product>(&sku.to_owned(), "List")
        .at(PRODUCTS)
        .view("created");
    form.render(html! {
        (listing_fields(&Product::default()))
        (form_field(&FormFieldProps::new("Price ($)", "price").required()))
        (form_field(&FormFieldProps::new("Reorder point", "reorder_point").kind(InputKind::Number).value("5").required()))
        (form_field(&FormFieldProps::new("Variant of SKU (optional)", "variant_of")))
        (submit("Create product", &form, ButtonVariant::Primary))
    })
}

/// Success after listing a SKU.
#[must_use]
pub fn product_created(view: View<'_, Product>) -> Markup {
    if !view.state.listed {
        return html! {};
    }
    let form = CommandForm::new::<Product>(view.id, "List")
        .at(PRODUCTS)
        .view("created");
    created(
        &form,
        "Product created",
        Some(("Manage product", &format!("/admin/inventory/{}", view.id))),
    )
}

/// Edit and archive at the version the admin saw. These forms deliberately do not live-patch.
#[must_use]
pub fn listing_view(view: View<'_, Product>) -> Markup {
    if !view.state.listed {
        return create_product_form(view.id);
    }
    if view.state.archived {
        return html! { p { "Archived. History and existing reservations are kept." } };
    }
    let edit = CommandForm::new::<Product>(view.id, "EditListing")
        .at(PRODUCTS)
        .view("listing")
        .expect_version(view.version);
    let archive = CommandForm::new::<Product>(view.id, "Archive")
        .at(PRODUCTS)
        .view("listing")
        .expect_version(view.version);
    html! {
        (edit.render(html! { (listing_fields(view.state)) (submit("Save listing", &edit, ButtonVariant::Primary)) }))
        (archive.render(html! {
            (form_field(&FormFieldProps::new("Archive reason", "reason")))
            (submit("Archive product", &archive, ButtonVariant::Danger))
        }))
    }
}

fn stock_feature<S: Store + 'static>() -> Feature<Product, S> {
    Feature::new(stock_view)
        .at(STOCK)
        .authorize(crate::identity::staff_authorize(&["admin", "ops"]))
        .view("stock", stock_view)
        .example(
            "SKU-TEST",
            Product {
                listed: true,
                ..Product::default()
            },
        )
}

/// Receive, adjust and set the threshold, with explicit optimistic concurrency.
#[must_use]
pub fn stock_view(view: View<'_, Product>) -> Markup {
    if !view.state.listed {
        return html! {};
    }
    let form = |cmd| {
        CommandForm::new::<Product>(view.id, cmd)
            .at(STOCK)
            .view("stock")
            .expect_version(view.version)
    };
    let receive = form("Restock");
    let adjust = form("AdjustStock");
    let reorder = form("SetReorderPoint");
    html! {
        h3 { "Receive stock" }
        (receive.render(html! {
            (form_field(&FormFieldProps::new("Units received", "qty").kind(InputKind::Number).required()))
            (form_field(&FormFieldProps::new("Delivery reference", "reference").required()))
            (submit("Receive stock", &receive, ButtonVariant::Primary))
        }))
        h3 { "Adjust stock" }
        (adjust.render(html! {
            (select(&SelectProps { name: "reason".into(), label: "Reason".into(),
                choices: pawtrace::product::AdjustReason::ALL.iter().map(|r| Choice::new(r.as_str(), r.label())).collect(),
                ..SelectProps::default() }))
            (form_field(&FormFieldProps::new("Units added or removed (signed)", "change").kind(InputKind::Number).required()))
            (form_field(&FormFieldProps::new("Reference or note", "note")))
            (submit("Adjust stock", &adjust, ButtonVariant::Secondary))
        }))
        @if !view.state.archived {
            h3 { "Reorder point" }
            (reorder.render(html! {
                (form_field(&FormFieldProps::new("Reorder at", "reorder_point").kind(InputKind::Number).value(view.state.reorder_point.to_string()).required()))
                (submit("Set reorder point", &reorder, ButtonVariant::Secondary))
            }))
        }
    }
}

// ------------------------------------------------------------------- customer

fn customer_feature<S: Store + 'static>() -> Feature<Customer, S> {
    let known = Customer {
        known: true,
        notes: 2,
        ..Customer::default()
    };
    Feature::new(note_view)
        .at(CUSTOMERS)
        .authorize(crate::identity::staff_authorize(&[
            "admin", "ops", "support",
        ]))
        .view("note", note_view)
        .example("known", known)
}

/// The add-a-note form. The note itself shows up in the live notes list beside it.
#[must_use]
pub fn note_view(view: View<'_, Customer>) -> Markup {
    if !view.state.known {
        return html! { p.muted { "Notes can be kept once the customer has ordered." } };
    }
    let form = CommandForm::new::<Customer>(view.id, "AddNote")
        .at(CUSTOMERS)
        .view("note");
    form.render(html! {
        (form_field(&FormFieldProps::new("Add a note", "body").id(format!("note-{}", view.id)).kind(InputKind::Multiline).required()
            .hint(format!("{} kept so far. Signed with your name.", plural(u64::from(view.state.notes), "note", "notes")))))
        (submit("Add note", &form, ButtonVariant::Secondary))
    })
}

// ------------------------------------------------------------------- follow-up

fn follow_up_feature<S: Store + 'static>() -> Feature<FollowUp, S> {
    let open = FollowUp {
        open: true,
        done: false,
        customer_id: "cus_maya".into(),
        due_on: "2026-12-08".into(),
    };
    let done = FollowUp {
        open: false,
        done: true,
        ..open.clone()
    };
    Feature::new(follow_up_card)
        .at(FOLLOW_UPS)
        .authorize(crate::identity::staff_authorize(&[
            "admin", "ops", "support",
        ]))
        .view("card", follow_up_card)
        .view("created", follow_up_created)
        .example("open", open)
        .example("done", done)
}

/// The schedule form for a new follow-up with id `id`, for `customer_id`. Put it beside the
/// `created` view of the same id, which shows the follow-up once it is scheduled.
#[must_use]
pub fn schedule_form(id: &str, customer_id: &str, today: &str) -> Markup {
    let form = CommandForm::new::<FollowUp>(&id.to_owned(), "Schedule")
        .at(FOLLOW_UPS)
        .view("created");
    form.render(html! {
        input type="hidden" name="customer_id" value=(customer_id);
        div.form-grid {
            (form_field(&FormFieldProps::new("Due", "due_on").id(format!("due-{id}")).kind(InputKind::Date).value(today).required()))
            (form_field(&FormFieldProps::new("What to do", "note").id(format!("todo-{id}")).required()))
        }
        (submit("Schedule follow-up", &form, ButtonVariant::Secondary))
    })
}

/// One follow-up: when, and a form to close it with an outcome.
#[must_use]
pub fn follow_up_card(view: View<'_, FollowUp>) -> Markup {
    follow_up_body(&view, "card")
}

/// A follow-up being scheduled: nothing until it is, then a success line and its card.
#[must_use]
pub fn follow_up_created(view: View<'_, FollowUp>) -> Markup {
    let f = view.state;
    if !f.open && !f.done {
        return html! {};
    }
    let schedule = CommandForm::new::<FollowUp>(view.id, "Schedule")
        .at(FOLLOW_UPS)
        .view("created");
    let again = format!("/admin/customers/{}", f.customer_id);
    html! {
        (created(&schedule, "Follow-up scheduled", Some(("Schedule another", &again))))
        (follow_up_body(&view, "created"))
    }
}

/// `in_view` is the view this sits in, so the complete form asks for it back.
fn follow_up_body(view: &View<'_, FollowUp>, in_view: &'static str) -> Markup {
    let f = view.state;
    if !f.open && !f.done {
        return html! {};
    }
    html! {
        div.follow-up {
            p.follow-up-due {
                (badge::badge(&badge::BadgeProps::dot(if f.done { "Done" } else { "Open" }, if f.done { Tone::Ok } else { Tone::Info })))
                " Due " (iso_day(&f.due_on))
            }
            @if f.open {
                @let form = CommandForm::new::<FollowUp>(view.id, "Complete").at(FOLLOW_UPS).view(in_view);
                (form.render(html! {
                    div.inline-form {
                        (form_field(&FormFieldProps::new("Outcome", "outcome").id(format!("outcome-{}", view.id)).required()))
                        (submit("Done", &form, ButtonVariant::Secondary))
                    }
                }))
            }
        }
    }
}

// ------------------------------------------------------------------- purchase order

fn purchase_order_feature<S: Store + 'static>() -> Feature<PurchaseOrder, S> {
    let at = |status| PurchaseOrder {
        status,
        sku: "SKU-1042".into(),
        qty: 24,
    };
    Feature::new(purchase_order_card)
        .at(PURCHASE_ORDERS)
        .authorize(crate::identity::staff_authorize(&["admin", "ops"]))
        .view("card", purchase_order_card)
        .view("created", purchase_order_created)
        .example("draft", at(PoStatus::Draft))
        .example("submitted", at(PoStatus::Submitted))
        .example("received", at(PoStatus::Received))
}

/// The draft form for a new purchase order `id`, prefilled. Put it beside the `created` view
/// of the same id.
#[must_use]
pub fn draft_form(
    id: &str,
    supplier_id: &str,
    sku: &str,
    qty: u32,
    unit_cost_cents: u64,
) -> Markup {
    let form = CommandForm::new::<PurchaseOrder>(&id.to_owned(), "Draft")
        .at(PURCHASE_ORDERS)
        .view("created");
    form.render(html! {
        input type="hidden" name="supplier_id" value=(supplier_id);
        input type="hidden" name="sku" value=(sku);
        input type="hidden" name="unit_cost_cents" value=(unit_cost_cents);
        div.inline-form {
            (form_field(&FormFieldProps::new("Units", "qty").id(format!("qty-{id}")).kind(InputKind::Number).value(qty.to_string()).required()))
            (submit("Draft PO", &form, ButtonVariant::Secondary))
        }
    })
}

/// Where a purchase order is and what can happen next. Empty until drafted.
#[must_use]
pub fn purchase_order_card(view: View<'_, PurchaseOrder>) -> Markup {
    let po = view.state;
    let form = |command: &str| {
        CommandForm::new::<PurchaseOrder>(view.id, command)
            .at(PURCHASE_ORDERS)
            .view("card")
    };
    let cancel = |f: &CommandForm| {
        f.render(html! {
            input type="hidden" name="reason" value="Cancelled from the back office";
            (submit("Cancel", f, ButtonVariant::Ghost))
        })
    };
    match po.status {
        PoStatus::New => html! {},
        PoStatus::Draft => {
            let submit_form = form("Submit");
            let cancel_form = form("CancelPo");
            html! {
                div.po-actions {
                    (badge::badge(&badge::BadgeProps::pill("Draft", Tone::Neutral)))
                    (submit_form.render(html! { (submit("Send to supplier", &submit_form, ButtonVariant::Primary)) }))
                    (cancel(&cancel_form))
                }
            }
        }
        PoStatus::Submitted => {
            let receive = form("Receive");
            let cancel_form = form("CancelPo");
            html! {
                div.po-actions {
                    (badge::badge(&badge::BadgeProps::pill("Submitted", Tone::Info)))
                    (receive.render(html! { (submit(&format!("Receive {} units", po.qty), &receive, ButtonVariant::Primary)) }))
                    (cancel(&cancel_form))
                }
            }
        }
        PoStatus::Received => html! {
            div.po-actions {
                (badge::badge(&badge::BadgeProps::pill("Received", Tone::Ok)))
                span.muted { (po.qty) " units of " (po.sku) " are on the shelf." }
            }
        },
        PoStatus::Cancelled => html! {
            div.po-actions { (badge::badge(&badge::BadgeProps::pill("Cancelled", Tone::Bad))) }
        },
    }
}

/// A purchase order being drafted: nothing until it is, then a success line with a link.
#[must_use]
pub fn purchase_order_created(view: View<'_, PurchaseOrder>) -> Markup {
    if view.state.status == PoStatus::New {
        return html! {};
    }
    let draft = CommandForm::new::<PurchaseOrder>(view.id, "Draft")
        .at(PURCHASE_ORDERS)
        .view("created");
    let link = format!("/admin/purchase-orders/{}", view.id);
    created(
        &draft,
        &format!("{} drafted", view.id),
        Some(("Open it", &link)),
    )
}

// ------------------------------------------------------------------- supplier

fn supplier_feature<S: Store + 'static>() -> Feature<Supplier, S> {
    let registered = Supplier {
        registered: true,
        lead_time_days: 5,
    };
    Feature::new(supplier_terms)
        .at(SUPPLIERS)
        .authorize(crate::identity::staff_authorize(&["admin"]))
        .view("terms", supplier_terms)
        .view("created", supplier_created)
        .example("registered", registered)
}

/// The update-terms form, prefilled from the supplier's row; asks for `terms` back.
#[must_use]
pub fn terms_form(id: &str, email: &str, lead_time_days: u32) -> Markup {
    let form = CommandForm::new::<Supplier>(&id.to_owned(), "UpdateTerms")
        .at(SUPPLIERS)
        .view("terms");
    form.render(html! {
        div.form-grid {
            (form_field(&FormFieldProps::new("Order email", "email").id(format!("email-{id}")).kind(InputKind::Email).value(email).required()))
            (form_field(&FormFieldProps::new("Lead time (days)", "lead_time_days").id(format!("lead-{id}")).kind(InputKind::Number).value(lead_time_days.to_string()).required()))
        }
        (submit("Save terms", &form, ButtonVariant::Secondary))
    })
}

/// The register form for a new supplier `id`; asks for `created` back.
#[must_use]
pub fn register_form(id: &str) -> Markup {
    let form = CommandForm::new::<Supplier>(&id.to_owned(), "Register")
        .at(SUPPLIERS)
        .view("created");
    form.render(html! {
        div.form-grid {
            (form_field(&FormFieldProps::new("Name", "name").id(format!("name-{id}")).required()))
            (form_field(&FormFieldProps::new("Order email", "email").id(format!("email-{id}")).kind(InputKind::Email).required()))
            (form_field(&FormFieldProps::new("Lead time (days)", "lead_time_days").id(format!("lead-{id}")).kind(InputKind::Number).value("7").required()))
        }
        (submit("Register supplier", &form, ButtonVariant::Primary))
    })
}

/// The supplier's lead time, as the aggregate holds it.
#[must_use]
pub fn supplier_terms(view: View<'_, Supplier>) -> Markup {
    if !view.state.registered {
        return html! {};
    }
    html! { p.muted { (plural(u64::from(view.state.lead_time_days), "day", "days")) " from order to delivery" } }
}

/// Nothing until the supplier is registered, then a success line.
#[must_use]
pub fn supplier_created(view: View<'_, Supplier>) -> Markup {
    if !view.state.registered {
        return html! {};
    }
    let form = CommandForm::new::<Supplier>(view.id, "Register")
        .at(SUPPLIERS)
        .view("created");
    created(
        &form,
        "Supplier registered",
        Some(("See the list", "/admin/suppliers")),
    )
}
