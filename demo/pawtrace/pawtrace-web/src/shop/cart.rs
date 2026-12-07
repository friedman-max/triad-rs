//! The cart as a triad-web feature: one aggregate, three views.
//!
//! | View | Where | Forms |
//! |---|---|---|
//! | main | `/cart` | one less, one more, remove (per line) |
//! | `badge` | every shop header | none; "Add to cart" on a product page asks for it back |
//! | `checkout` | `/checkout` | `CheckOut` |
//!
//! All three are live: a line confirmed by the stock process updates every open view.

use pawtrace::Delivery;
use pawtrace::cart::{Cart, CartStatus};
use pawtrace::shared::FREE_SHIPPING_CENTS;
use triad_runtime::Store;
use triad_web::maud::{Markup, html};
use triad_web::{CommandForm, Feature, View, busy};

use crate::components::Tone;
use crate::components::alert::{AlertProps, alert};
use crate::components::button::{ButtonProps, ButtonVariant};
use crate::components::cart_line::{CartLineProps, cart_line, cart_line_with};
use crate::components::empty_state::{EmptyStateProps, empty_state};
use crate::components::form_field::{FormFieldProps, form_field};
use crate::components::icon::{Icon, svg};
use crate::components::input::InputKind;
use crate::components::order_totals::{OrderTotalsProps, order_totals};
use crate::components::select::{Choice, SelectKind, SelectProps, select};
use crate::components::shop_header::cart_button;
use crate::components::{Size, button::button};
use crate::format::money;
use crate::session::customer_of;

/// Where the cart's routes live.
pub const BASE: &str = "/cart";

/// The feature: live routes and form routes for every cart view.
pub fn feature<S: Store + 'static>() -> Feature<Cart, S> {
    let open = Cart {
        lines: vec![pawtrace::cart::CartLine {
            line: pawtrace::Line {
                sku: "SKU-1042".into(),
                name: "Kibble".into(),
                unit_cents: 6_400,
                qty: 1,
            },
            confirmed: true,
        }],
        ..Cart::default()
    };
    Feature::new(cart_view)
        .at(BASE)
        .authorize(crate::identity::shop_authorize)
        .map_id(crate::identity::own_cart)
        .view("badge", badge_view)
        .view("checkout", checkout_view)
        .example("cart_example", open)
        .example("cart_empty", Cart::default())
}

fn line_props(cart: &Cart) -> Vec<CartLineProps> {
    cart.lines
        .iter()
        .map(|l| CartLineProps {
            sku: l.line.sku.clone(),
            name: l.line.name.clone(),
            unit_cents: l.line.unit_cents,
            qty: l.line.qty,
            pending: !l.confirmed,
        })
        .collect()
}

fn notice(cart: &Cart) -> Markup {
    html! {
        @if let Some(text) = &cart.notice {
            @let declined = text.to_lowercase().contains("declin");
            (alert(&AlertProps {
                title: if declined { "Your card was declined".into() } else { "Your cart changed".into() },
                body: Some(if declined { format!("{}. Your cart is just as you left it; try another card.", text.trim_end_matches('.')) } else { text.clone() }),
                tone: if declined { Tone::Bad } else { Tone::Warn },
                ..AlertProps::default()
            }))
        }
    }
}

fn icon_submit(label: &str, icon: Icon, form: &CommandForm, danger: bool) -> Markup {
    html! {
        button.icon-button.icon-button-danger[danger] type="submit" aria-label=(label) data-attr:disabled=(busy(form)) { (svg(icon, 16)) }
    }
}

fn controls(id: &String, line: &CartLineProps) -> Markup {
    let less = CommandForm::new::<Cart>(id, "DecreaseItem")
        .at(BASE)
        .instance(&line.sku);
    let more = CommandForm::new::<Cart>(id, "AddItem")
        .at(BASE)
        .instance(&line.sku);
    let remove = CommandForm::new::<Cart>(id, "RemoveItem")
        .at(BASE)
        .instance(&line.sku);
    let name = if line.name.is_empty() {
        &line.sku
    } else {
        &line.name
    };
    html! {
        (less.render(html! {
            input type="hidden" name="sku" value=(line.sku);
            (icon_submit(&format!("One less {name}"), Icon::Minus, &less, false))
        }))
        span.qty-value aria-label=(format!("Quantity {}", line.qty)) { (line.qty) }
        (more.render(html! {
            input type="hidden" name="sku" value=(line.sku);
            input type="hidden" name="qty" value="1";
            (icon_submit(&format!("One more {name}"), Icon::Plus, &more, false))
        }))
        (remove.render(html! {
            input type="hidden" name="sku" value=(line.sku);
            (icon_submit(&format!("Remove {name}"), Icon::Trash, &remove, true))
        }))
    }
}

fn standard_shipping(subtotal: u64) -> u64 {
    Delivery::Standard.shipping_cents(subtotal)
}

/// The cart page's content.
#[must_use]
pub fn cart_view(view: View<'_, Cart>) -> Markup {
    let cart = view.state;
    if cart.status == CartStatus::CheckedOut {
        return placing(cart);
    }
    if cart.lines.is_empty() {
        return html! {
            (notice(cart))
            (empty_state(&EmptyStateProps {
                icon: Icon::Cart,
                title: "Your cart is empty".into(),
                body: "Find something your pet will love. Stock is held for you as soon as it is in your cart.".into(),
                action: Some(("Shop best sellers".into(), "/".into())),
            }))
        };
    }
    let subtotal = cart.subtotal_cents();
    let to_free = FREE_SHIPPING_CENTS.saturating_sub(subtotal);
    html! {
        div.cart-layout {
            section.cart-panel aria-labelledby="cart-lines-title" {
                h2.sr-only id="cart-lines-title" { "Items" }
                (notice(cart))
                ul.cart-lines {
                    @for line in line_props(cart) { (cart_line_with(&line, controls(view.id, &line))) }
                }
            }
            aside.cart-summary aria-labelledby="cart-summary-title" {
                h2.card-title id="cart-summary-title" { "Summary" }
                (order_totals(&OrderTotalsProps { subtotal_cents: subtotal, shipping_cents: Some(standard_shipping(subtotal)), delivery: Some("Standard".into()) }))
                @if to_free > 0 {
                    p.muted.small { "Add " (money(to_free)) " more for free standard shipping." }
                }
                @if cart.has_pending() {
                    (button(&ButtonProps::new("Checking stock…").size(Size::Lg).wide().state(crate::components::button::ButtonState::Loading)))
                } @else {
                    (button(&ButtonProps::new("Check out").size(Size::Lg).wide().icon(Icon::ArrowRight).href("/checkout")))
                }
            }
        }
    }
}

fn placing(cart: &Cart) -> Markup {
    let order = cart.order_id.clone().unwrap_or_default();
    let href = format!("/account/orders/{order}");
    html! {
        // The cart region can be patched again while the browser is leaving; a second
        // `assign` would abort the first navigation, so the page navigates once.
        div.placing role="status" data-init=(format!("window.ptPlacing || (window.ptPlacing = true, window.location.assign('{href}'))")) {
            span.btn-spinner aria-hidden="true" {}
            p { "Placing your order…" }
            a.link href=(href) { "Follow order " (order) }
        }
    }
}

/// The header's cart button.
#[must_use]
pub fn badge_view(view: View<'_, Cart>) -> Markup {
    cart_button(view.state.item_count())
}

/// A fresh order id for the checkout form.
fn new_order_id() -> String {
    let simple = uuid::Uuid::now_v7().simple().to_string();
    format!("ord_{}", &simple[simple.len() - 8..])
}

/// The checkout page's content: the form beside the order summary.
#[must_use]
pub fn checkout_view(view: View<'_, Cart>) -> Markup {
    let cart = view.state;
    if cart.status == CartStatus::CheckedOut {
        return placing(cart);
    }
    if cart.lines.is_empty() {
        return empty_state(&EmptyStateProps {
            icon: Icon::Cart,
            title: "Nothing to check out".into(),
            body: "Your cart is empty.".into(),
            action: Some(("Back to the shop".into(), "/".into())),
        });
    }
    let subtotal = cart.subtotal_cents();
    let form = CommandForm::new::<Cart>(view.id, "CheckOut")
        .at(BASE)
        .view("checkout");
    let delivery = |d: Delivery, when: &str| {
        let cost = d.shipping_cents(subtotal);
        let price = if cost == 0 {
            "Free".to_owned()
        } else {
            money(cost)
        };
        Choice::new(format!("{d:?}"), d.label()).hint(format!("{price} · {when}"))
    };
    let field = |label: &str, name: &str| {
        FormFieldProps::new(label, name)
            .id(format!("checkout-{name}"))
            .required()
    };
    html! {
        div.checkout-layout {
            (form.render(html! {
                input type="hidden" name="order_id" value=(new_order_id());
                input type="hidden" name="customer_id" value=(customer_of(view.id));
                (notice(cart))
                fieldset.form-section {
                    legend.form-section-title { "Contact" }
                    div.form-grid {
                        (form_field(&field("Full name", "name").autocomplete("name")))
                        (form_field(&field("Email", "email").kind(InputKind::Email).autocomplete("email")))
                    }
                }
                fieldset.form-section {
                    legend.form-section-title { "Shipping address" }
                    (form_field(&field("Street address", "address").autocomplete("street-address")))
                    div.form-grid {
                        (form_field(&field("City", "city").autocomplete("address-level2")))
                        (form_field(&field("Postal code", "postal_code").autocomplete("postal-code").hint("Like V5L 3X2")))
                    }
                }
                (select(&SelectProps {
                    name: "delivery".into(),
                    label: "Delivery".into(),
                    kind: SelectKind::Cards,
                    selected: Some("Standard".into()),
                    choices: vec![
                        delivery(Delivery::Standard, "3 to 5 days"),
                        delivery(Delivery::Express, "tomorrow"),
                        delivery(Delivery::Pickup, "ready in 2 hours"),
                    ],
                    ..SelectProps::default()
                }))
                fieldset.form-section {
                    legend.form-section-title { "Payment" }
                    (form_field(&field("Card number", "card_number").autocomplete("cc-number").hint("Demo cards: 4242 4242 4242 4242 is approved, 4000 0000 0000 0002 is declined.")))
                }
                (button(&ButtonProps::new("Place order").size(Size::Lg).wide().busy(busy(&form))))
                p.muted.small { "No card is charged: this is a demo shop." }
            }))
            aside.cart-summary aria-labelledby="checkout-summary-title" {
                h2.card-title id="checkout-summary-title" { "Your order" }
                ul.cart-lines.cart-lines-compact {
                    @for line in line_props(cart) { (cart_line(&line)) }
                }
                (order_totals(&OrderTotalsProps { subtotal_cents: subtotal, shipping_cents: None, delivery: None }))
                (button(&ButtonProps::new("Edit cart").variant(ButtonVariant::Ghost).href("/cart")))
            }
        }
    }
}
