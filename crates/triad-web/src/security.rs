//! Browser security for every web route: a Content-Security-Policy on responses, and a check
//! that state-changing requests come from Datastar on this site (CSRF).

use axum::extract::Request;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

/// The policy sent with every response from a [`WebApp`](crate::WebApp).
///
/// Datastar evaluates `data-*` expressions with `Function`, so scripts need `'unsafe-eval'`.
/// Everything is served from this origin: no CDN, no inline scripts.
pub const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self' 'unsafe-eval'; \
     style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; \
     frame-ancestors 'none'; base-uri 'self'; form-action 'self'";

/// [`CONTENT_SECURITY_POLICY`] with same-origin framing allowed (`frame-ancestors 'self'`), for
/// debug pages the dev dashboard at `/_triad` shows in a frame: the component gallery, a guided
/// tour. Set it on the response yourself; the layer keeps a policy that is already there.
pub const FRAMEABLE_CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self' 'unsafe-eval'; \
     style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; \
     frame-ancestors 'self'; base-uri 'self'; form-action 'self'";

pub(crate) async fn layer(request: Request, next: Next) -> Response {
    if !is_safe(request.method()) {
        let check = if is_session_form(request.uri().path()) {
            session_form_same_origin(request.headers())
        } else {
            same_site_datastar(request.headers())
        };
        if let Err(reason) = check {
            tracing::warn!(reason, path = %request.uri().path(), "rejected cross-site request");
            return (StatusCode::FORBIDDEN, reason).into_response();
        }
    }
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers
        .entry(header::CONTENT_SECURITY_POLICY)
        .or_insert(HeaderValue::from_static(CONTENT_SECURITY_POLICY));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers
        .entry(header::REFERRER_POLICY)
        .or_insert(HeaderValue::from_static("same-origin"));
    response
}

/// Sign-in forms navigate the document and set a cookie. They are not Datastar commands.
/// A cross-site post can still `Set-Cookie`, so the post itself must be same-origin.
fn is_session_form(path: &str) -> bool {
    matches!(
        path,
        "/login" | "/signup" | "/logout" | "/admin/login" | "/admin/logout"
    )
}

/// Accept the post when `Origin` matches `Host`, or `Sec-Fetch-Site` is `same-origin`.
/// A cross-site fetch is refused even if `Origin` was omitted.
fn session_form_same_origin(headers: &HeaderMap) -> Result<(), &'static str> {
    if let Some(site) = headers
        .get("sec-fetch-site")
        .and_then(|value| value.to_str().ok())
    {
        if site != "same-origin" {
            return Err("sign-in is accepted only from this site");
        }
    }
    let origin_present = headers.get(header::ORIGIN).is_some();
    if origin_present && !origin_matches_host(headers) {
        return Err("the request's Origin does not match this site");
    }
    if origin_matches_host(headers) || sec_fetch_same_origin(headers) {
        Ok(())
    } else {
        Err("sign-in is accepted only from this site")
    }
}

fn sec_fetch_same_origin(headers: &HeaderMap) -> bool {
    headers
        .get("sec-fetch-site")
        .and_then(|value| value.to_str().ok())
        == Some("same-origin")
}

fn origin_matches_host(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let Some(host) = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .filter(|host| !host.is_empty())
    else {
        return false;
    };
    let origin_host = origin
        .split_once("://")
        .map_or(origin, |(_, rest)| rest)
        .trim_end_matches('/');
    origin_host.eq_ignore_ascii_case(host)
}

fn is_safe(method: &Method) -> bool {
    matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

/// A state-changing request must carry `Datastar-Request: true` (a header a plain cross-site
/// `<form>` cannot set), and its `Origin`, when sent, must match `Host`.
fn same_site_datastar(headers: &HeaderMap) -> Result<(), &'static str> {
    if headers
        .get("datastar-request")
        .and_then(|v| v.to_str().ok())
        != Some("true")
    {
        return Err("commands are accepted from Datastar requests only (Datastar-Request: true)");
    }
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else {
        return Ok(());
    };
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let origin_host = origin
        .split_once("://")
        .map_or(origin, |(_, rest)| rest)
        .trim_end_matches('/');
    if !host.is_empty() && origin_host.eq_ignore_ascii_case(host) {
        Ok(())
    } else {
        Err("the request's Origin does not match this site")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frameable_policy_differs_only_in_who_may_frame() {
        assert_eq!(
            FRAMEABLE_CONTENT_SECURITY_POLICY
                .replace("frame-ancestors 'self'", "frame-ancestors 'none'"),
            CONTENT_SECURITY_POLICY
        );
    }

    fn headers(list: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (k, v) in list {
            map.insert(*k, HeaderValue::from_static(v));
        }
        map
    }

    #[test]
    fn only_same_site_datastar_requests_pass() {
        assert!(same_site_datastar(&headers(&[])).is_err());
        assert!(same_site_datastar(&headers(&[("datastar-request", "true")])).is_ok());
        let same = [
            ("datastar-request", "true"),
            ("host", "localhost:3000"),
            ("origin", "http://localhost:3000"),
        ];
        assert!(same_site_datastar(&headers(&same)).is_ok());
        let cross = [
            ("datastar-request", "true"),
            ("host", "localhost:3000"),
            ("origin", "https://evil.example"),
        ];
        assert!(same_site_datastar(&headers(&cross)).is_err());
    }

    #[test]
    fn sign_in_posts_need_a_same_origin_signal() {
        assert!(session_form_same_origin(&headers(&[])).is_err());
        assert!(session_form_same_origin(&headers(&[("sec-fetch-site", "same-origin")])).is_ok());
        let same = [
            ("host", "localhost:3000"),
            ("origin", "http://localhost:3000"),
        ];
        assert!(session_form_same_origin(&headers(&same)).is_ok());
        let cross = [
            ("host", "localhost:3000"),
            ("origin", "https://evil.example"),
            ("sec-fetch-site", "cross-site"),
        ];
        assert!(session_form_same_origin(&headers(&cross)).is_err());
        let fetch_only = [("sec-fetch-site", "cross-site")];
        assert!(session_form_same_origin(&headers(&fetch_only)).is_err());
    }
}
