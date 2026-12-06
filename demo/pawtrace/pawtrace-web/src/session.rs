//! Shop and staff sessions. A cookie is an opaque token. The server-side record (see
//! [`crate::accounts`]) says which customer, cart or staff member it is. Guest tokens that
//! have not logged in still name `cart_<token>` and `cus_<token>`.

use axum::http::header::{COOKIE, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue};
use axum::response::Response;

use crate::components::theme_toggle::{self, ThemeChoice};

/// The shop session cookie's name.
pub const COOKIE_NAME: &str = "pt_session";
/// The staff session cookie's name. Separate from the shop cookie: a shopper cannot open
/// the back office with it.
pub const ADMIN_COOKIE: &str = "pt_admin";

/// Set by the session middleware when this request is HTTPS. Cookie writers read it.
/// A client-supplied copy is stripped first, so it is not `x-forwarded-proto`.
pub const HTTPS_MARK: &str = "x-pawtrace-https";

/// Whether the middleware marked this request as HTTPS.
#[must_use]
pub fn https_marked(headers: &HeaderMap) -> bool {
    headers
        .get(HTTPS_MARK)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value == "1")
}

/// One visitor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    token: String,
    customer_id: String,
    cart_id: String,
    /// Signed in to an account, not browsing as a guest.
    pub account: bool,
    /// Account or staff name, when there is one.
    pub name: String,
    /// Staff role when this request also carries a staff session. Shop pages ignore it.
    pub staff_role: Option<String>,
    /// The theme cookie.
    pub theme: ThemeChoice,
    /// `Secure` on a cookie minted for this request.
    secure: bool,
    fresh: bool,
}

/// A cookie value.
pub fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty())
}

/// A token we are willing to treat as a session id.
pub fn valid_token(token: &str) -> bool {
    (6..=32).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

impl Session {
    /// The session in the request's cookies, or a new guest.
    ///
    /// Identity headers set by the session middleware win over deriving ids from the token,
    /// so a logged-in shopper's cart is the account cart rather than `cart_<token>`.
    #[must_use]
    pub fn from_headers(headers: &HeaderMap) -> Self {
        let theme =
            cookie(headers, theme_toggle::COOKIE).map_or(ThemeChoice::System, ThemeChoice::parse);
        let secure = https_marked(headers);
        let staff_role = header(headers, pawtrace::access::HDR_ROLE).map(str::to_owned);
        let name = header(headers, pawtrace::access::HDR_NAME)
            .unwrap_or("")
            .to_owned();
        if let (Some(customer_id), Some(cart_id)) = (
            header(headers, pawtrace::access::HDR_CUSTOMER),
            header(headers, pawtrace::access::HDR_CART),
        ) {
            return Self {
                token: cookie(headers, COOKIE_NAME).unwrap_or("").to_owned(),
                customer_id: customer_id.to_owned(),
                cart_id: cart_id.to_owned(),
                account: header(headers, "x-pawtrace-account").is_some(),
                name,
                staff_role,
                theme,
                secure,
                fresh: false,
            };
        }
        match cookie(headers, COOKIE_NAME).filter(|t| valid_token(t)) {
            Some(token) => Self {
                customer_id: format!("cus_{token}"),
                cart_id: format!("cart_{token}"),
                token: token.to_owned(),
                account: false,
                name,
                staff_role,
                theme,
                secure,
                fresh: false,
            },
            None => {
                let simple = uuid::Uuid::now_v7().simple().to_string();
                let token = simple[simple.len() - 12..].to_owned();
                Self {
                    customer_id: format!("cus_{token}"),
                    cart_id: format!("cart_{token}"),
                    token,
                    account: false,
                    // A staff session has no shop cookie. Keep the name the middleware set.
                    name,
                    staff_role,
                    theme,
                    secure,
                    fresh: true,
                }
            }
        }
    }

    /// A fixed guest session, for tests.
    #[must_use]
    pub fn fixed(token: &str) -> Self {
        Self {
            customer_id: format!("cus_{token}"),
            cart_id: format!("cart_{token}"),
            token: token.to_owned(),
            account: false,
            name: String::new(),
            staff_role: None,
            theme: ThemeChoice::System,
            secure: false,
            fresh: false,
        }
    }

    /// This visitor's cart.
    #[must_use]
    pub fn cart_id(&self) -> String {
        self.cart_id.clone()
    }

    /// This visitor as a customer.
    #[must_use]
    pub fn customer_id(&self) -> String {
        self.customer_id.clone()
    }

    /// The cookie token.
    #[must_use]
    pub fn token(&self) -> &str {
        &self.token
    }

    /// Sets the cookie on a response if the session is new.
    pub fn stamp(&self, response: &mut Response) {
        if !self.fresh {
            return;
        }
        let value = crate::accounts::cookie_value(COOKIE_NAME, &self.token, self.secure);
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
        assert!(minted.fresh && valid_token(&minted.token));
    }

    #[test]
    fn a_new_guest_cookie_is_secure_only_when_the_request_is_https() {
        let plain = Session::from_headers(&HeaderMap::new());
        let mut response = Response::new(axum::body::Body::empty());
        plain.stamp(&mut response);
        let cookie = response
            .headers()
            .get(SET_COOKIE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("");
        assert!(cookie.contains("HttpOnly"), "{cookie}");
        assert!(!cookie.contains("Secure"), "{cookie}");

        let mut headers = HeaderMap::new();
        headers.insert(HTTPS_MARK, HeaderValue::from_static("1"));
        let secure = Session::from_headers(&headers);
        let mut response = Response::new(axum::body::Body::empty());
        secure.stamp(&mut response);
        let cookie = response
            .headers()
            .get(SET_COOKIE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("");
        assert!(cookie.contains("Secure"), "{cookie}");
    }
}
