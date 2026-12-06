//! Sign-up, login, logout and the profile. Passwords are checked here and stored as Argon2id
//! hashes. The domain commands carry the name and email only.

use axum::Router;
use axum::extract::Form;
use axum::extract::{Path, Query, State};
use axum::http::header::{CONTENT_TYPE, SET_COOKIE};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::Deserialize;
use triad_core::Ctx;
use triad_http::Shared;
use triad_runtime::Store;
use triad_web::maud::{Markup, html};
use triad_web::{CommandForm, Feature, View, WebApp};

use pawtrace::customer::{Customer, CustomerCommand, Register, SaveAddress, UpdateProfile};
use pawtrace::views::CustomerRow;

use crate::accounts::{self, Accounts, DEMO_CUSTOMER_EMAIL, DEMO_CUSTOMER_PASSWORD};
use crate::components::auth_layout::{AuthField, AuthLayoutProps, AuthLink, auth_layout};
use crate::components::button::{ButtonProps, button};
use crate::components::form_field::{FormFieldProps, form_field};
use crate::components::input::InputKind;
use crate::components::tabs::{Tab, TabsKind, TabsProps, tabs};
use crate::driver;
use crate::identity::{self, login_location, own_customer, safe_next, shop_authorize};
use crate::read::query;
use crate::session::{self, Session};
use crate::shell::{ShopNav, auth_document, is_datastar, patch, respond, shop_page};
use crate::shop::cart::{self, BASE as CART_BASE};

/// Where profile commands are posted.
pub const FORMS: &str = "/account/forms";

/// The profile feature: only the signed-in customer's own id.
pub fn feature<S: Store + 'static>() -> Feature<Customer, S> {
    Feature::new(profile_forms)
        .at(FORMS)
        .authorize(shop_authorize)
        .map_id(own_customer)
}

fn profile_forms(view: View<'_, Customer>) -> Markup {
    let profile = CommandForm::new::<Customer>(view.id, "UpdateProfile").at(FORMS);
    html! {
        (profile.render(html! {
            div.stack {
                (field("Name", "name", InputKind::Text, &view.state.name, true))
                (field("Email", "email", InputKind::Email, &view.state.email, true))
                (field("Phone", "phone", InputKind::Tel, &view.state.phone, false))
                (button(&ButtonProps::new("Save profile").busy(triad_web::busy(&profile))))
            }
        }))
    }
}

/// The address book, on its own page at `/account/addresses`.
fn address_forms(view: View<'_, Customer>) -> Markup {
    let address = CommandForm::new::<Customer>(view.id, "SaveAddress").at(FORMS);
    html! {
        ul.address-list {
            @for address in &view.state.addresses {
                li { strong { (address.label) } " " (address.line) ", " (address.city) " " (address.postal_code)
                    @if address.default { " · default" }
                }
            }
        }
        (address.render(html! {
            div.stack {
                input type="hidden" name="id" value=(fresh_address_id());
                input type="hidden" name="default" value="true";
                (field("Label", "label", InputKind::Text, "Home", false))
                (field("Street", "line", InputKind::Text, "", true))
                (field("City", "city", InputKind::Text, "", true))
                (field("Postal code", "postal_code", InputKind::Text, "", true))
                (button(&ButtonProps::new("Save address").busy(triad_web::busy(&address))))
            }
        }))
    }
}

/// Profile, orders and addresses. The current item is the one `path` is under.
#[must_use]
pub fn account_nav(path: &str) -> Markup {
    let selected = if path.starts_with("/account/orders") {
        "orders"
    } else if path.starts_with("/account/addresses") {
        "addresses"
    } else {
        "profile"
    };
    tabs(&TabsProps {
        label: "Account".into(),
        id: "account".into(),
        tabs: vec![
            Tab {
                key: "profile".into(),
                label: "Profile".into(),
                href: Some("/account".into()),
                body: String::new(),
            },
            Tab {
                key: "orders".into(),
                label: "Orders".into(),
                href: Some("/account/orders".into()),
                body: String::new(),
            },
            Tab {
                key: "addresses".into(),
                label: "Addresses".into(),
                href: Some("/account/addresses".into()),
                body: String::new(),
            },
        ],
        selected: selected.into(),
        kind: TabsKind::Links,
    })
}

/// A labelled field, shared with the back-office login.
pub fn field(label: &str, name: &str, kind: InputKind, value: &str, required: bool) -> Markup {
    let mut props = FormFieldProps::new(label, name).kind(kind);
    if required {
        props = props.required();
    }
    if !value.is_empty() {
        props = props.value(value);
    }
    form_field(&props)
}

fn fresh_address_id() -> String {
    let simple = uuid::Uuid::now_v7().simple().to_string();
    format!("addr_{}", &simple[simple.len() - 8..])
}

/// Shop account routes.
pub fn routes<S: Store + 'static>(runtime: Shared<S>) -> Router {
    Router::new()
        .route("/login", get(login_page).post(login::<S>))
        .route("/login/forgot", get(forgot))
        .route("/signup", get(signup_page).post(signup::<S>))
        .route("/logout", post(logout))
        .route("/account", get(profile::<S>))
        .route("/account/addresses", get(addresses::<S>))
        .with_state(runtime)
}

/// Mounts the feature. Called from the shop module.
pub fn mount<S: Store + 'static>(web: WebApp<S>) -> WebApp<S> {
    web.feature(feature())
}

#[derive(Deserialize)]
struct LoginForm {
    email: String,
    password: String,
    #[serde(default)]
    next: String,
}

#[derive(Deserialize)]
struct SignupForm {
    name: String,
    email: String,
    password: String,
    #[serde(default)]
    next: String,
}

#[derive(Deserialize, Default)]
struct NextQuery {
    #[serde(default)]
    next: String,
}

async fn login_page(headers: HeaderMap, Query(query): Query<NextQuery>) -> Response {
    auth_screen(&headers, false, login_props(None, &query.next))
}

async fn signup_page(headers: HeaderMap, Query(query): Query<NextQuery>) -> Response {
    auth_screen(&headers, false, signup_props(None, &query.next))
}

async fn forgot(headers: HeaderMap) -> Response {
    auth_screen(
        &headers,
        false,
        AuthLayoutProps {
            title: "Forgot password".into(),
            lede: "This demo does not send email. The passwords are fake and listed in the README."
                .into(),
            links: vec![
                AuthLink {
                    label: "Back to log in".into(),
                    href: "/login".into(),
                },
                AuthLink {
                    label: "Back to the shop".into(),
                    href: "/".into(),
                },
            ],
            ..AuthLayoutProps::default()
        },
    )
}

fn auth_screen(headers: &HeaderMap, admin: bool, props: AuthLayoutProps) -> Response {
    let session = Session::from_headers(headers);
    respond(
        &session,
        StatusCode::OK,
        auth_document(&props.title, session.theme, admin, auth_layout(&props)),
    )
}

fn auth_failure(headers: &HeaderMap, admin: bool, props: AuthLayoutProps) -> Response {
    if is_datastar(headers) {
        let message = props.error.clone();
        return patch(&html! { p #auth-error .form-error role="alert" { (message) } });
    }
    auth_screen(headers, admin, props)
}

fn auth_success(headers: &HeaderMap, location: &str, cookie: &str) -> Response {
    if is_datastar(headers) {
        return Response::builder()
            .status(StatusCode::OK)
            .header(SET_COOKIE, cookie)
            .header(CONTENT_TYPE, "text/event-stream")
            .body(axum::body::Body::from(crate::shell::auth_redirect(
                location,
            )))
            .unwrap_or_else(|_| StatusCode::SEE_OTHER.into_response());
    }
    redirect_cookie(location, cookie)
}

fn credential_fields(email_complete: &str, password_complete: &str) -> Vec<AuthField> {
    vec![
        AuthField {
            label: "Email".into(),
            name: "email".into(),
            kind: InputKind::Email,
            autocomplete: email_complete.into(),
            autofocus: true,
        },
        AuthField {
            label: "Password".into(),
            name: "password".into(),
            kind: InputKind::Password,
            autocomplete: password_complete.into(),
            autofocus: false,
        },
    ]
}

fn carry(path: &str, next: &str) -> String {
    if next.is_empty() {
        path.to_owned()
    } else {
        login_location(path, next)
    }
}

fn login_props(error: Option<&str>, next: &str) -> AuthLayoutProps {
    AuthLayoutProps {
        title: "Log in".into(),
        lede: "Use the email and password on your Pawtrace account.".into(),
        error: error.unwrap_or("").into(),
        action: "/login".into(),
        submit: "Log in".into(),
        fields: credential_fields("username", "current-password"),
        links: vec![
            AuthLink {
                label: "Create an account".into(),
                href: carry("/signup", next),
            },
            AuthLink {
                label: "Forgot password".into(),
                href: "/login/forgot".into(),
            },
            AuthLink {
                label: "Back to the shop".into(),
                href: "/".into(),
            },
        ],
        note: format!(
            "Demo shopper: {DEMO_CUSTOMER_EMAIL} / {DEMO_CUSTOMER_PASSWORD}. These are fake passwords, listed in the README."
        ),
        next: next.to_owned(),
        ..AuthLayoutProps::default()
    }
}

fn signup_props(error: Option<&str>, next: &str) -> AuthLayoutProps {
    AuthLayoutProps {
        title: "Create account".into(),
        lede: "A profile, an address book, and your orders, on this shop.".into(),
        error: error.unwrap_or("").into(),
        action: "/signup".into(),
        submit: "Create account".into(),
        fields: vec![
            AuthField {
                label: "Name".into(),
                name: "name".into(),
                kind: InputKind::Text,
                autocomplete: "name".into(),
                autofocus: true,
            },
            AuthField {
                label: "Email".into(),
                name: "email".into(),
                kind: InputKind::Email,
                autocomplete: "email".into(),
                autofocus: false,
            },
            AuthField {
                label: "Password".into(),
                name: "password".into(),
                kind: InputKind::Password,
                autocomplete: "new-password".into(),
                autofocus: false,
            },
        ],
        links: vec![
            AuthLink {
                label: "Log in".into(),
                href: carry("/login", next),
            },
            AuthLink {
                label: "Back to the shop".into(),
                href: "/".into(),
            },
        ],
        next: next.to_owned(),
        ..AuthLayoutProps::default()
    }
}

async fn login<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    headers: HeaderMap,
    Form(form): Form<LoginForm>,
) -> Response {
    let accounts = Accounts::shared();
    let Ok(account) = accounts.check_customer(&form.email, &form.password) else {
        return auth_failure(
            &headers,
            false,
            login_props(Some("That email and password do not match."), &form.next),
        );
    };
    let session = Session::from_headers(&headers);
    if session.cart_id() != account.cart_id {
        merge_cart(&runtime, &session.cart_id(), &account).await;
    }
    let token = accounts.rotate_shop(session.token(), &account);
    auth_success(
        &headers,
        &safe_next(&form.next, "/account"),
        &accounts::set_cookie(&headers, session::COOKIE_NAME, &token),
    )
}

async fn signup<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    headers: HeaderMap,
    Form(form): Form<SignupForm>,
) -> Response {
    let session = Session::from_headers(&headers);
    // Make sure the guest token is in the store before sign-up reads it.
    let _ = Accounts::shared().shop(session.token());
    let accounts = Accounts::shared();
    let view = match accounts.sign_up(session.token(), &form.name, &form.email, &form.password) {
        Ok(view) => view,
        Err(error) => {
            return auth_failure(&headers, false, signup_props(Some(&error), &form.next));
        }
    };
    let mut ctx = Ctx::new(driver::now_ms());
    ctx.actor = Some(view.customer_id.clone());
    let command = CustomerCommand::Register(Register {
        name: form.name.trim().to_owned(),
        email: form.email.trim().to_owned(),
    });
    if let Err(error) = runtime
        .execute::<Customer>(&view.customer_id, &command, &ctx)
        .await
    {
        tracing::info!(%error, "sign-up register was refused");
    }
    let token = accounts.rotate_shop(session.token(), &view);
    auth_success(
        &headers,
        &safe_next(&form.next, "/account"),
        &accounts::set_cookie(&headers, session::COOKIE_NAME, &token),
    )
}

async fn logout(headers: HeaderMap) -> Response {
    if let Some(token) = identity::shop_token(&headers) {
        Accounts::shared().close_shop(&token);
    }
    redirect_cookie("/", &accounts::clear_cookie(&headers, session::COOKIE_NAME))
}

async fn profile<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    headers: HeaderMap,
) -> Response {
    let session = Session::from_headers(&headers);
    let cart = cart_badge(&runtime, &session).await;
    if !session.account {
        let body = html! {
            (account_nav("/account"))
            h1.page-title { "Your account" }
            p { "You are checking out as a guest. Create an account to keep a profile, addresses and your order history." }
            p { a.btn.btn-primary href=(login_location("/signup", "/account")) { "Create account" } " " a.btn.btn-secondary href=(login_location("/login", "/account")) { "Log in" } }
            p { a.link href="/account/orders" { "Orders from this browser" } }
        };
        return respond(
            &session,
            StatusCode::OK,
            shop_page(
                "Your account",
                &session,
                &ShopNav::at("/account"),
                cart,
                body,
            ),
        );
    }
    let row = query::<CustomerRow, S>(
        &runtime,
        "CustomerDetail",
        serde_json::json!({"customer_id": session.customer_id()}),
    )
    .await;
    let customer = loaded_customer(&runtime, &session.customer_id()).await;
    let forms = profile_forms(View {
        id: &session.customer_id(),
        state: &customer,
        version: 0,
    });
    let body = html! {
        (account_nav("/account"))
        h1.page-title { (session.name.clone()) }
        p.muted { (row.as_ref().map(|r| r.email.clone()).unwrap_or_default()) }
        (forms)
        form method="post" action="/logout" { button.btn.btn-ghost type="submit" { "Log out" } }
    };
    respond(
        &session,
        StatusCode::OK,
        shop_page(
            "Your account",
            &session,
            &ShopNav::at("/account"),
            cart,
            body,
        ),
    )
}

async fn addresses<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    headers: HeaderMap,
) -> Response {
    let session = Session::from_headers(&headers);
    if !session.account {
        let mut response = redirect_cookie(&login_location("/login", "/account/addresses"), "");
        session.stamp(&mut response);
        return response;
    }
    let cart = cart_badge(&runtime, &session).await;
    let customer = loaded_customer(&runtime, &session.customer_id()).await;
    let forms = address_forms(View {
        id: &session.customer_id(),
        state: &customer,
        version: 0,
    });
    let body = html! {
        (account_nav("/account/addresses"))
        h1.page-title { "Addresses" }
        (forms)
    };
    respond(
        &session,
        StatusCode::OK,
        shop_page(
            "Addresses",
            &session,
            &ShopNav::at("/account/addresses"),
            cart,
            body,
        ),
    )
}

async fn cart_badge<S: Store + 'static>(runtime: &Shared<S>, session: &Session) -> Markup {
    let id = session.cart_id();
    let loaded = runtime.load::<pawtrace::cart::Cart>(&id).await.ok();
    let (state, version) = loaded.map_or_else(
        || (pawtrace::cart::Cart::default(), 0),
        |loaded| (loaded.state, loaded.version),
    );
    triad_web::live_view::<pawtrace::cart::Cart>(
        CART_BASE,
        &id,
        "badge",
        version,
        cart::badge_view(View {
            id: &id,
            state: &state,
            version,
        }),
    )
}

async fn loaded_customer<S: Store + 'static>(runtime: &Shared<S>, id: &str) -> Customer {
    runtime
        .load::<Customer>(&id.to_owned())
        .await
        .map(|loaded| loaded.state)
        .unwrap_or_default()
}

async fn merge_cart<S: Store + 'static>(
    runtime: &Shared<S>,
    guest_cart: &str,
    account: &accounts::ShopView,
) {
    if guest_cart == account.cart_id {
        return;
    }
    let Ok(guest) = runtime
        .load::<pawtrace::cart::Cart>(&guest_cart.to_owned())
        .await
    else {
        return;
    };
    let lines: Vec<pawtrace::cart::MergeLine> = guest
        .state
        .lines
        .iter()
        .filter(|line| line.line.qty > 0)
        .map(|line| pawtrace::cart::MergeLine {
            sku: line.line.sku.clone(),
            qty: line.line.qty,
        })
        .collect();
    if lines.is_empty() {
        return;
    }
    let mut ctx = Ctx::new(driver::now_ms());
    ctx.actor = Some(account.customer_id.clone());
    ctx.tenant = Some("process".into());
    let command = pawtrace::cart::CartCommand::Merge(pawtrace::cart::Merge {
        from_cart_id: guest_cart.to_owned(),
        lines,
    });
    if runtime
        .execute::<pawtrace::cart::Cart>(&account.cart_id, &command, &ctx)
        .await
        .is_ok()
    {
        let _ = driver::settle(runtime, &driver::now_ms).await;
    }
}

fn redirect_cookie(location: &str, cookie: &str) -> Response {
    let mut builder = Response::builder()
        .status(StatusCode::SEE_OTHER)
        .header("location", location);
    if !cookie.is_empty() {
        builder = builder.header(SET_COOKIE, cookie);
    }
    builder
        .body(axum::body::Body::empty())
        .unwrap_or_else(|_| StatusCode::SEE_OTHER.into_response())
}

/// Silence unused imports in case a form type is only named in the feature.
#[allow(dead_code)]
fn _types(_: UpdateProfile, _: SaveAddress, _: Path<String>) {}
