//! `auth_layout`: a sign-in page with no shop or admin navigation. A wordmark, then one
//! centered card: the form, its error, and the links that belong with it.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::{Component, Layout};
use triad_web::maud::{Markup, html};

use super::button::{ButtonProps, button};
use super::form_field::{FormFieldProps, form_field};
use super::icon::{Icon, svg};
use super::input::InputKind;
use super::link::{LinkKind, LinkProps, link};

/// One field in the card.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AuthField {
    /// Visible label.
    pub label: String,
    /// Form name.
    pub name: String,
    /// Input type.
    pub kind: InputKind,
    /// `autocomplete` token.
    pub autocomplete: String,
    /// Focus this field when the page loads.
    pub autofocus: bool,
}

/// A text link under the form.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AuthLink {
    /// Visible text.
    pub label: String,
    /// Target.
    pub href: String,
}

/// The sign-in card.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AuthLayoutProps {
    /// Page heading.
    pub title: String,
    /// One line under the heading.
    pub lede: String,
    /// Inline error. Empty when the form is fine; the element stays so Datastar can fill it.
    pub error: String,
    /// Form action.
    pub action: String,
    /// Submit label. Empty when the card has no form (the forgot page).
    pub submit: String,
    /// Fields, in order.
    pub fields: Vec<AuthField>,
    /// Links under the form: sign up, forgot, back to the shop.
    pub links: Vec<AuthLink>,
    /// Small print under the links.
    pub note: String,
    /// The back-office wordmark.
    pub admin: bool,
    /// Where to return after a successful sign-in. Empty on the gallery cards.
    pub next: String,
}

fn field(props: &AuthField) -> Markup {
    let mut input = FormFieldProps::new(&props.label, &props.name)
        .kind(props.kind)
        .required();
    if !props.autocomplete.is_empty() {
        input = input.autocomplete(&props.autocomplete);
    }
    if props.autofocus {
        input = input.autofocus();
    }
    form_field(&input)
}

/// The card. `extra` is markup after the fields and before the submit button (a hidden `next`).
#[must_use]
pub fn auth_layout_with(props: &AuthLayoutProps, extra: Markup) -> Markup {
    let home = if props.admin { "/admin" } else { "/" };
    html! {
        a.skip-link href="#main" { "Skip to the form" }
        main.auth-page id="main" tabindex="-1" {
            div.auth-card {
                // The admin logo's visible text ("Pawtrace Admin") is its name; axe rejects a label that
                // differs from what is shown (label-content-name-mismatch).
                a.logo href=(home) aria-label=[(!props.admin).then_some("Pawtrace home")] {
                    span.logo-mark { (svg(Icon::Paw, 20)) }
                    span.logo-text { "Pawtrace" }
                    @if props.admin { span.logo-tag { "Admin" } }
                }
                h1.auth-title { (props.title) }
                @if !props.lede.is_empty() { p.auth-lede { (props.lede) } }
                @if props.submit.is_empty() && props.fields.is_empty() {
                    @if !props.error.is_empty() { p #auth-error .form-error role="alert" { (props.error) } }
                } @else {
                    form.auth-form id="auth-form" method="post" action=(props.action)
                        data-on:submit__prevent="@post(el.getAttribute('action'), {contentType: 'form'})" {
                        @for field in &props.fields { (field_markup(field)) }
                        (extra)
                        div #auth-go {}
                        p #auth-error .form-error role=[(!props.error.is_empty()).then_some("alert")] { (props.error) }
                        (button(&ButtonProps::new(&props.submit).wide()))
                    }
                }
                @if !props.links.is_empty() {
                    nav.auth-links aria-label="Account" {
                        @for item in &props.links {
                            (link(&LinkProps { label: item.label.clone(), href: item.href.clone(), kind: LinkKind::Inline, ..LinkProps::default() }))
                        }
                    }
                }
                @if !props.note.is_empty() { p.auth-note { (props.note) } }
            }
        }
    }
}

fn field_markup(props: &AuthField) -> Markup {
    field(props)
}

/// Renders the card from its props, including a hidden `next` when one is set.
#[must_use]
pub fn auth_layout(props: &AuthLayoutProps) -> Markup {
    let extra = if props.next.is_empty() {
        html! {}
    } else {
        html! { input type="hidden" name="next" value=(props.next); }
    };
    auth_layout_with(props, extra)
}

fn login_fields() -> Vec<AuthField> {
    vec![
        AuthField {
            label: "Email".into(),
            name: "email".into(),
            kind: InputKind::Email,
            autocomplete: "username".into(),
            autofocus: true,
        },
        AuthField {
            label: "Password".into(),
            name: "password".into(),
            kind: InputKind::Password,
            autocomplete: "current-password".into(),
            autofocus: false,
        },
    ]
}

fn link_to(label: &str, href: &str) -> AuthLink {
    AuthLink {
        label: label.into(),
        href: href.into(),
    }
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<AuthLayoutProps> {
    Component::new("auth_layout", auth_layout)
        .group("Shells")
        .layout(Layout::Fullscreen)
        .notes("A sign-in page: wordmark only, no shop or admin nav, one centered card. The error element is always there so a Datastar patch can fill it. The first field is focused.")
        .example("login", AuthLayoutProps {
            title: "Log in".into(),
            lede: "Use the email and password on your Pawtrace account.".into(),
            action: "/login".into(),
            submit: "Log in".into(),
            fields: login_fields(),
            links: vec![
                link_to("Create an account", "/signup"),
                link_to("Forgot password", "/login/forgot"),
                link_to("Back to the shop", "/"),
            ],
            note: "Demo shopper: maya@pawtrace.demo / demo-shopper".into(),
            ..AuthLayoutProps::default()
        })
        .example("login_error", AuthLayoutProps {
            title: "Log in".into(),
            lede: "Use the email and password on your Pawtrace account.".into(),
            error: "That email and password do not match.".into(),
            action: "/login".into(),
            submit: "Log in".into(),
            fields: login_fields(),
            links: vec![link_to("Create an account", "/signup"), link_to("Forgot password", "/login/forgot")],
            ..AuthLayoutProps::default()
        })
        .example("signup", AuthLayoutProps {
            title: "Create account".into(),
            lede: "A profile, an address book, and your orders, on this shop.".into(),
            action: "/signup".into(),
            submit: "Create account".into(),
            fields: vec![
                AuthField { label: "Name".into(), name: "name".into(), kind: InputKind::Text, autocomplete: "name".into(), autofocus: true },
                AuthField { label: "Email".into(), name: "email".into(), kind: InputKind::Email, autocomplete: "email".into(), autofocus: false },
                AuthField { label: "Password".into(), name: "password".into(), kind: InputKind::Password, autocomplete: "new-password".into(), autofocus: false },
            ],
            links: vec![link_to("Log in", "/login"), link_to("Back to the shop", "/")],
            ..AuthLayoutProps::default()
        })
        .example("staff", AuthLayoutProps {
            title: "Back office".into(),
            lede: "Staff sign in. A shop account cannot open this page.".into(),
            action: "/admin/login".into(),
            submit: "Log in".into(),
            fields: login_fields(),
            links: vec![link_to("Back to the shop", "/")],
            note: "Sam Rivera · sam@pawtrace.demo".into(),
            admin: true,
            ..AuthLayoutProps::default()
        })
        .example("forgot", AuthLayoutProps {
            title: "Forgot password".into(),
            lede: "This demo does not send email. The passwords are fake and listed in the README.".into(),
            links: vec![link_to("Back to log in", "/login"), link_to("Back to the shop", "/")],
            ..AuthLayoutProps::default()
        })
}
