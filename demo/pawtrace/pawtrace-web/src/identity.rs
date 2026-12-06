//! Session middleware and the authorize hooks the features and queries call.
//!
//! The middleware strips any client-supplied identity header, then sets them from the cookie's
//! server-side session. Query `authorize` / `scope` and `Feature::authorize` read those headers,
//! so a forged header or another customer's id does not get through.

use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, Request, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use triad_core::Ctx;
use triad_http::{Problem, QueryRoute, Shared};
use triad_runtime::Store;
use triad_web::Denied;

use crate::accounts::{self, Accounts};
use crate::driver;
use crate::session::{self, ADMIN_COOKIE, COOKIE_NAME, HTTPS_MARK};

/// Runs before every page, command and query. Client-supplied actor and identity headers are
/// removed; the cookie is the only credential.
pub async fn identify(request: Request<Body>, next: Next) -> Response {
    let (mut parts, body) = request.into_parts();
    let https = request_is_https(&parts.headers, &parts.uri, trust_proxy());
    scrub(&mut parts.headers);
    if https {
        insert(&mut parts.headers, HTTPS_MARK, "1");
    }
    let accounts = Accounts::shared();
    if let Some(token) = accounts::shop_cookie(&parts.headers) {
        if let Some(shop) = accounts.shop(token) {
            insert(
                &mut parts.headers,
                pawtrace::access::HDR_CUSTOMER,
                &shop.customer_id,
            );
            insert(
                &mut parts.headers,
                pawtrace::access::HDR_CART,
                &shop.cart_id,
            );
            if shop.account {
                insert(&mut parts.headers, "x-pawtrace-account", "1");
                if !shop.name.is_empty() {
                    insert(&mut parts.headers, pawtrace::access::HDR_NAME, &shop.name);
                }
            }
        }
    }
    if let Some(token) = accounts::admin_cookie(&parts.headers) {
        if let Some(admin) = accounts.admin(token) {
            insert(
                &mut parts.headers,
                pawtrace::access::HDR_STAFF,
                &admin.staff_id,
            );
            insert(&mut parts.headers, pawtrace::access::HDR_ROLE, &admin.role);
            insert(&mut parts.headers, pawtrace::access::HDR_NAME, &admin.name);
            insert(&mut parts.headers, "x-actor", &admin.name);
            insert(&mut parts.headers, "x-tenant", &admin.role);
        }
    }
    next.run(Request::from_parts(parts, body)).await
}

fn scrub(headers: &mut HeaderMap) {
    for name in [
        pawtrace::access::HDR_CUSTOMER,
        pawtrace::access::HDR_CART,
        pawtrace::access::HDR_STAFF,
        pawtrace::access::HDR_ROLE,
        pawtrace::access::HDR_NAME,
        "x-pawtrace-account",
        "x-actor",
        "x-tenant",
        HTTPS_MARK,
    ] {
        headers.remove(name);
    }
}

/// Whether the cookie should be `Secure`.
///
/// `axum::serve` delivers origin-form targets (`/`), so a live request has no URI scheme.
/// On this server `Secure` comes from `trust_proxy` and `x-forwarded-proto: https`
/// (`PAWTRACE_TRUST_PROXY=1`). A URI that already carries an `https` scheme also counts;
/// the listener does not produce one.
#[must_use]
pub fn request_is_https(headers: &HeaderMap, uri: &Uri, trust_proxy: bool) -> bool {
    if uri
        .scheme_str()
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https"))
    {
        return true;
    }
    trust_proxy
        && headers
            .get("x-forwarded-proto")
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.eq_ignore_ascii_case("https"))
}

fn trust_proxy() -> bool {
    matches!(
        std::env::var("PAWTRACE_TRUST_PROXY").ok().as_deref(),
        Some("1" | "true" | "yes")
    )
}

fn insert(headers: &mut HeaderMap, name: &'static str, value: &str) {
    if let Ok(value) = HeaderValue::from_str(value) {
        headers.insert(name, value);
    }
}

/// Shop commands: the signed cookie's customer, and the cart id in `ctx.tenant` so `map_id`
/// can refuse another cart.
pub fn shop_authorize(headers: &HeaderMap) -> Result<Ctx, Denied> {
    let customer = headers
        .get(pawtrace::access::HDR_CUSTOMER)
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| Denied::unauthenticated("Reload the page to start a session."))?;
    let cart = headers
        .get(pawtrace::access::HDR_CART)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    let mut ctx = Ctx::new(driver::now_ms());
    ctx.actor = Some(customer.to_owned());
    ctx.tenant = Some(cart.to_owned());
    Ok(ctx)
}

/// The cart id in the path must be this session's cart.
pub fn own_cart(ctx: &Ctx, raw: &str) -> Result<String, Denied> {
    match ctx.tenant.as_deref() {
        Some(cart) if cart == raw => Ok(raw.to_owned()),
        _ => Err(Denied::forbidden("That cart belongs to someone else.")),
    }
}

/// The customer id in the path must be this session's customer.
pub fn own_customer(ctx: &Ctx, raw: &str) -> Result<String, Denied> {
    match ctx.actor.as_deref() {
        Some(customer) if customer == raw => Ok(raw.to_owned()),
        _ => Err(Denied::forbidden("That account belongs to someone else.")),
    }
}

/// Staff commands. `allowed` is `admin`, `ops`, `support`.
pub fn staff_authorize(
    allowed: &'static [&'static str],
) -> impl Fn(&HeaderMap) -> Result<Ctx, Denied> + Clone {
    move |headers: &HeaderMap| {
        let role = headers
            .get(pawtrace::access::HDR_ROLE)
            .and_then(|value| value.to_str().ok())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| Denied::unauthenticated("Sign in to the back office."))?;
        if !allowed.contains(&role) {
            return Err(Denied::forbidden("Your role cannot do that."));
        }
        let name = headers
            .get(pawtrace::access::HDR_NAME)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("Staff");
        let mut ctx = Ctx::new(driver::now_ms());
        ctx.actor = Some(name.to_owned());
        ctx.tenant = Some(role.to_owned());
        Ok(ctx)
    }
}

/// A live or JSON query route that uses the declaration's authorize and scope hooks.
pub fn guarded_query<S: Store + 'static>(runtime: &Shared<S>, name: &str) -> QueryRoute<S> {
    let mut route = QueryRoute::new(name);
    let public = matches!(name, "ProductDetail" | "Catalog" | "BestSellers");
    if let Some(declaration) = runtime.queries().iter().find(|query| query.name() == name) {
        if let Some(hook) = declaration.authorize_hook().cloned() {
            route = route.authorize(move |headers| {
                hook(&header_view(headers)).map_err(|failure| {
                    Problem::new(
                        StatusCode::from_u16(failure.status).unwrap_or(StatusCode::UNAUTHORIZED),
                        "triad.unauthorized",
                        failure.detail,
                    )
                })
            });
        }
        if declaration.authorize_hook().is_none() && !public {
            route = route.authorize(|headers| {
                if headers.get(pawtrace::access::HDR_STAFF).is_some()
                    && headers.get(pawtrace::access::HDR_ROLE).is_some()
                {
                    Ok(())
                } else {
                    Err(Problem::new(
                        StatusCode::UNAUTHORIZED,
                        "triad.unauthorized",
                        "Sign in to the back office.",
                    ))
                }
            });
        }
        if let Some(hook) = declaration.scope_hook().cloned() {
            route = route.scope(move |headers, params| {
                hook(&header_view(headers), params).map_err(|failure| {
                    Problem::new(
                        StatusCode::from_u16(failure.status).unwrap_or(StatusCode::FORBIDDEN),
                        "triad.unauthorized",
                        failure.detail,
                    )
                })
            });
        }
    }
    route
}

fn header_view(headers: &HeaderMap) -> triad_core::query::HeaderView {
    triad_core::query::HeaderView::new(headers.iter().filter_map(|(name, value)| {
        value
            .to_str()
            .ok()
            .map(|text| (name.as_str().to_owned(), text.to_owned()))
    }))
}

/// Redirects an unsigned staff request to the login page, remembering the URL that was
/// requested. Datastar gets 401.
pub async fn require_staff(request: Request<Body>, next: Next) -> Response {
    if accounts::admin_cookie(request.headers())
        .is_some_and(|token| Accounts::shared().admin(token).is_some())
        || request.uri().path() == "/admin/login"
    {
        return next.run(request).await;
    }
    if request.headers().contains_key("datastar-request") {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let requested = request
        .uri()
        .path_and_query()
        .map(|p| p.as_str())
        .unwrap_or("/admin");
    Response::builder()
        .status(StatusCode::SEE_OTHER)
        .header("location", login_location("/admin/login", requested))
        .body(Body::empty())
        .unwrap_or_else(|_| StatusCode::UNAUTHORIZED.into_response())
}

/// `/login?next=…` (or the staff login) with `next` percent-encoded.
#[must_use]
pub fn login_location(login: &str, next: &str) -> String {
    format!("{login}?next={}", encode_query(next))
}

/// A same-origin path to send someone after login.
///
/// Accepts only a single-slash path, optionally with a query. Absolute URLs, protocol-relative
/// URLs (`//host`), backslashes and control characters fall back to `fallback`, so `next`
/// cannot be an open redirect.
#[must_use]
pub fn safe_next(raw: &str, fallback: &str) -> String {
    let raw = raw.trim();
    if raw.is_empty()
        || raw
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return fallback.to_owned();
    }
    let decoded = percent_decode(raw);
    if is_local_path(&decoded) {
        decoded
    } else {
        fallback.to_owned()
    }
}

fn is_local_path(value: &str) -> bool {
    value.starts_with('/')
        && !value.starts_with("//")
        && !value.contains('\\')
        && !value.contains("://")
        && !value.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn encode_query(value: &str) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Shop cookie currently on the request, if any.
#[allow(dead_code)]
pub fn shop_token(headers: &HeaderMap) -> Option<String> {
    session::cookie(headers, COOKIE_NAME)
        .filter(|token| session::valid_token(token))
        .map(str::to_owned)
}

/// Staff cookie currently on the request.
pub fn admin_token(headers: &HeaderMap) -> Option<String> {
    session::cookie(headers, ADMIN_COOKIE)
        .filter(|token| session::valid_token(token))
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::{request_is_https, safe_next};
    use axum::http::Uri;

    #[test]
    fn next_stays_on_this_site() {
        assert_eq!(
            safe_next("/admin/orders/ord_1?status=Placed&page=2", "/admin"),
            "/admin/orders/ord_1?status=Placed&page=2"
        );
        assert_eq!(
            safe_next("%2Faccount%2Forders%3Fpage%3D2", "/account"),
            "/account/orders?page=2"
        );
        for off_site in [
            "https://evil.example/admin",
            "http://evil.example",
            "//evil.example",
            "//evil.example/admin",
            "///evil.example",
            "/\\evil.example",
            "\\\\evil.example",
            "%2F%2Fevil.example",
            "%5C%5Cevil.example",
            "https:evil.example",
            "/admin\r\nLocation: https://evil.example",
            "javascript:alert(1)",
            "/admin/login?next=https://evil.example",
        ] {
            assert_eq!(safe_next(off_site, "/admin"), "/admin", "{off_site}");
        }
        assert_eq!(safe_next("", "/account"), "/account");
        assert_eq!(safe_next("   ", "/account"), "/account");
    }

    #[test]
    fn https_comes_from_the_uri_or_a_trusted_proxy() {
        let mut headers = axum::http::HeaderMap::new();
        let http: Uri = "/".parse().unwrap();
        let https: Uri = "https://pawtrace.example/".parse().unwrap();
        assert!(
            !request_is_https(&headers, &http, false),
            "an origin-form request, which is what axum::serve delivers, is not HTTPS"
        );
        assert!(request_is_https(&headers, &https, false));
        headers.insert("x-forwarded-proto", "https".parse().unwrap());
        assert!(
            !request_is_https(&headers, &http, false),
            "a client-supplied header is not the connection"
        );
        assert!(
            request_is_https(&headers, &http, true),
            "the live HTTPS path is a trusted proxy on an origin-form request"
        );
    }
}
