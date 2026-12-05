//! The visitor's session: one cookie, minted on the first page. The cart and the customer are
//! named after it (`cart_<token>`, `cus_<token>`), so a page needs nothing else to find them.
//! There is no sign-in: this is a demo shop, and auth in triad-rs is a hook, not a system.

use axum::http::header::{COOKIE, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue};
use axum::response::Response;

use crate::components::theme_toggle::{self, ThemeChoice};

/// The session cookie's name.
pub const COOKIE_NAME: &str = "pt_session";

/// One visitor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    token: String,
    /// The theme cookie.
    pub theme: ThemeChoice,
    fresh: bool,
}

fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
}

fn valid(token: &str) -> bool {
    (6..=32).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

impl Session {
    /// The session in the request's cookies, or a new one.
    #[must_use]
    pub fn from_headers(headers: &HeaderMap) -> Self {
        let theme =
            cookie(headers, theme_toggle::COOKIE).map_or(ThemeChoice::System, ThemeChoice::parse);
        match cookie(headers, COOKIE_NAME).filter(|t| valid(t)) {
            Some(token) => Self {
                token: token.to_owned(),
                theme,
                fresh: false,
            },
            None => {
                let simple = uuid::Uuid::now_v7().simple().to_string();
                Self {
                    token: simple[simple.len() - 12..].to_owned(),
                    theme,
                    fresh: true,
                }
            }
        }
    }

    /// A fixed session, for tests.
    #[must_use]
    pub fn fixed(token: &str) -> Self {
        Self {
            token: token.to_owned(),
            theme: ThemeChoice::System,
            fresh: false,
        }
    }

    /// This visitor's cart.
    #[must_use]
    pub fn cart_id(&self) -> String {
        format!("cart_{}", self.token)
    }

    /// This visitor as a customer.
    #[must_use]
    pub fn customer_id(&self) -> String {
        format!("cus_{}", self.token)
    }

    /// Sets the cookie on a response if the session is new.
    pub fn stamp(&self, response: &mut Response) {
        if !self.fresh {
            return;
        }
        let value = format!(
            "{COOKIE_NAME}={}; Path=/; Max-Age=31536000; SameSite=Lax; HttpOnly",
            self.token
        );
        if let Ok(value) = HeaderValue::from_str(&value) {
            response.headers_mut().append(SET_COOKIE, value);
        }
    }
}

/// The customer that owns a cart: `cart_x` belongs to `cus_x`.
#[must_use]
pub fn customer_of(cart_id: &str) -> String {
    cart_id
        .strip_prefix("cart_")
        .map_or_else(|| format!("cus_{cart_id}"), |t| format!("cus_{t}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_comes_from_its_cookie_or_is_minted() {
        let mut headers = HeaderMap::new();
        headers.insert(
            COOKIE,
            HeaderValue::from_static("pt_theme=dark; pt_session=abc123def456"),
        );
        let s = Session::from_headers(&headers);
        assert_eq!(s.cart_id(), "cart_abc123def456");
        assert_eq!(s.customer_id(), customer_of(&s.cart_id()));
        assert_eq!(s.theme, ThemeChoice::Dark);

        headers.insert(COOKIE, HeaderValue::from_static("pt_session=../../etc"));
        let minted = Session::from_headers(&headers);
        assert!(minted.fresh && valid(&minted.token));
    }
}
