//! Back-office login. A separate cookie from the shop, so a shopper session cannot open `/admin`.

use axum::extract::{Form, Query};
use axum::http::header::{CONTENT_TYPE, SET_COOKIE};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use triad_web::maud::html;

use crate::accounts::{self, Accounts, DEMO_STAFF};
use crate::components::auth_layout::{AuthField, AuthLayoutProps, AuthLink, auth_layout};
use crate::components::input::InputKind;
use crate::identity::safe_next;
use crate::session::{self, Session};
use crate::shell::{auth_document, auth_redirect, is_datastar, patch, respond};

#[derive(Deserialize)]
pub(crate) struct LoginForm {
    email: String,
    password: String,
    #[serde(default)]
    next: String,
}

#[derive(Deserialize, Default)]
pub(crate) struct NextQuery {
    #[serde(default)]
    next: String,
}

pub(crate) async fn login_page(headers: HeaderMap, Query(query): Query<NextQuery>) -> Response {
    screen(&headers, None, &query.next)
}

pub(crate) async fn login(headers: HeaderMap, Form(form): Form<LoginForm>) -> Response {
    let Ok(staff) = Accounts::shared().check_staff(&form.email, &form.password) else {
        return screen(
            &headers,
            Some("That email and password do not match."),
            &form.next,
        );
    };
    let token = Accounts::shared().open_admin(&staff);
    let next = safe_next(&form.next, "/admin");
    let cookie = accounts::set_cookie(&headers, session::ADMIN_COOKIE, &token);
    signed_in(&headers, &next, &cookie)
}

pub(crate) async fn logout(headers: HeaderMap) -> Response {
    if let Some(token) = crate::identity::admin_token(&headers) {
        Accounts::shared().close_admin(&token);
    }
    Response::builder()
        .status(StatusCode::SEE_OTHER)
        .header(
            SET_COOKIE,
            accounts::clear_cookie(&headers, session::ADMIN_COOKIE),
        )
        .header("location", "/admin/login")
        .body(axum::body::Body::empty())
        .unwrap_or_else(|_| StatusCode::SEE_OTHER.into_response())
}

fn props(error: Option<&str>, next: &str) -> AuthLayoutProps {
    let note = DEMO_STAFF
        .iter()
        .map(|staff| format!("{}: {} / {}", staff.role, staff.email, staff.password))
        .collect::<Vec<_>>()
        .join(" · ");
    AuthLayoutProps {
        title: "Back office".into(),
        lede: "Staff sign in. A shop account cannot open this page.".into(),
        error: error.unwrap_or("").into(),
        action: "/admin/login".into(),
        submit: "Log in".into(),
        fields: vec![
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
        ],
        links: vec![AuthLink {
            label: "Back to the shop".into(),
            href: "/".into(),
        }],
        note: format!("{note}. These are fake demo passwords, listed in the README."),
        admin: true,
        next: next.to_owned(),
    }
}

fn screen(headers: &HeaderMap, error: Option<&str>, next: &str) -> Response {
    let session = Session::from_headers(headers);
    let props = props(error, next);
    if error.is_some() && is_datastar(headers) {
        let message = props.error.clone();
        return patch(&html! { p #auth-error .form-error role="alert" { (message) } });
    }
    respond(
        &session,
        StatusCode::OK,
        auth_document("Log in", session.theme, true, auth_layout(&props)),
    )
}

fn signed_in(headers: &HeaderMap, location: &str, cookie: &str) -> Response {
    if is_datastar(headers) {
        return Response::builder()
            .status(StatusCode::OK)
            .header(SET_COOKIE, cookie)
            .header(CONTENT_TYPE, "text/event-stream")
            .body(axum::body::Body::from(auth_redirect(location)))
            .unwrap_or_else(|_| StatusCode::SEE_OTHER.into_response());
    }
    Response::builder()
        .status(StatusCode::SEE_OTHER)
        .header(SET_COOKIE, cookie)
        .header("location", location)
        .body(axum::body::Body::empty())
        .unwrap_or_else(|_| StatusCode::SEE_OTHER.into_response())
}
