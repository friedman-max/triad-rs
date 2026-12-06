//! Direct loads, the active nav item, old URLs, and the post-login `next` redirect.

mod support;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt as _;
use support::{VISITOR, assert_light, get, router, seeded};
use tower::ServiceExt as _;

#[tokio::test]
async fn shop_routes_render_on_a_direct_load() {
    let app = router(&seeded().await);
    for (uri, text) in [
        ("/products", "Products"),
        ("/products/dog?sort=name", "Trailhead Salmon Kibble"),
        ("/products/SKU-1042", "Trailhead Salmon Kibble"),
        ("/cart", "Your cart"),
        ("/checkout", "Checkout"),
        ("/account", "Your account"),
        ("/account/orders", "Your orders"),
        ("/login", "Log in"),
        ("/signup", "Create account"),
        ("/login/forgot", "Forgot password"),
    ] {
        let (status, html) = get(&app, uri).await;
        assert_eq!(status, StatusCode::OK, "{uri}");
        assert!(html.contains(text), "{uri} missing {text}");
        assert_light(uri, &html);
    }
}

#[tokio::test]
async fn auth_pages_have_no_shop_or_admin_nav() {
    let app = router(&seeded().await);
    for uri in ["/login", "/signup", "/login/forgot", "/admin/login"] {
        let (status, html) = get(&app, uri).await;
        assert_eq!(status, StatusCode::OK, "{uri}");
        assert!(html.contains("auth-card"), "{uri}");
        assert!(!html.contains("shop-nav"), "{uri} still has the shop nav");
        assert!(!html.contains("sidebar"), "{uri} still has the admin nav");
        if uri != "/login/forgot" {
            assert!(html.contains("autocomplete="), "{uri}");
            assert!(html.contains("autofocus"), "{uri}");
            assert!(html.contains("id=\"auth-error\""), "{uri}");
        }
        assert_light(uri, &html);
    }
}

#[tokio::test]
async fn the_active_nav_item_matches_the_path() {
    let app = router(&seeded().await);
    let (_, shop) = get(&app, "/products/cat").await;
    assert!(shop.contains(r#"href="/products/cat" aria-current="page""#));
    assert!(!shop.contains(r#"href="/products/dog" aria-current="page""#));
    assert!(
        !shop.contains(r#"href="/products" aria-current="page""#),
        "a category page marks the category, not the products parent twice"
    );

    let (_, product) = get(&app, "/products/SKU-1042").await;
    assert!(product.contains(r#"href="/products" aria-current="page""#));
    assert!(!product.contains(r#"href="/products/dog" aria-current="page""#));

    let (_, orders) = get(&app, "/account/orders").await;
    assert!(orders.contains(r#"href="/account/orders" aria-current="page""#));

    let (_, admin) = get(&app, "/admin/customers?q=maya").await;
    assert!(admin.contains(r#"href="/admin/customers" aria-current="page""#));
    assert!(!admin.contains(r#"href="/admin/orders" aria-current="page""#));

    let (_, detail) = get(&app, "/admin/orders/ord_1064").await;
    assert!(detail.contains(r#"href="/admin/orders" aria-current="page""#));
    assert!(!detail.contains(r#"href="/admin/customers" aria-current="page""#));

    let (_, audit) = get(&app, "/admin/audit?page=1").await;
    assert!(audit.contains(r#"href="/admin/audit" aria-current="page""#));
    assert!(audit.contains("Audit"), "{audit}");
}

#[tokio::test]
async fn old_shop_urls_redirect_and_deep_links_survive_a_refresh() {
    let app = router(&seeded().await);
    let (status, location) = redirect(&app, "/c/dog?sort=price_asc").await;
    assert_eq!(status, StatusCode::PERMANENT_REDIRECT);
    assert_eq!(location, "/products/dog?sort=price_asc");

    let (status, location) = redirect(&app, "/orders/ord_1064").await;
    assert_eq!(status, StatusCode::PERMANENT_REDIRECT);
    assert_eq!(location, "/account/orders/ord_1064");

    let (status, html) = get(&app, "/admin/orders?status=Placed&page=1").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        html.contains("Awaiting payment") || html.contains("ord_"),
        "{html}"
    );
    assert!(html.contains("status=Placed"));

    let (status, html) = get(&app, "/admin/panels/reorder").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("panel-reorder"), "{html}");
}

#[tokio::test]
async fn login_returns_to_next_and_rejects_off_site_urls() {
    let app = router(&seeded().await);

    let (status, location) = redirect_of(&app, "/admin/orders/ord_1064", None).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert!(
        location.contains("/admin/login?next="),
        "unsigned staff go to the staff login: {location}"
    );
    assert!(location.contains("ord_1064"), "{location}");

    let (status, location) = redirect_of(&app, "/account/addresses", None).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert!(
        location.contains("/login?next="),
        "a guest address book goes to the shop login: {location}"
    );

    let patched = post_login_body(
        &app,
        "/admin/login",
        "email=sam%40pawtrace.demo&password=demo-admin&next=%2Fadmin%2Forders%2Ford_1064",
        true,
    )
    .await;
    assert_eq!(patched.0, StatusCode::OK);
    assert!(
        patched
            .1
            .contains("window.location.assign('/admin/orders/ord_1064')"),
        "Datastar is told to continue to the deep link: {}",
        patched.1
    );

    let back = post_login(
        &app,
        "/admin/login",
        "email=sam%40pawtrace.demo&password=demo-admin&next=%2Fadmin%2Forders%2Ford_1064",
    )
    .await;
    assert_eq!(back.0, StatusCode::SEE_OTHER);
    assert_eq!(back.1, "/admin/orders/ord_1064");

    for next in [
        "https://evil.example/admin",
        "//evil.example/phish",
        "%2F%2Fevil.example",
        "/\\\\evil.example",
    ] {
        let (status, location) = post_login(
            &app,
            "/admin/login",
            &format!("email=sam%40pawtrace.demo&password=demo-admin&next={next}"),
        )
        .await;
        assert_eq!(status, StatusCode::SEE_OTHER, "{next}");
        assert_eq!(location, "/admin", "rejected {next} -> {location}");
    }
}

#[tokio::test]
async fn a_guest_cookie_stays_plain_on_the_origin_form_the_server_sees() {
    let app = router(&seeded().await);

    // `axum::serve` delivers `GET /`, not an absolute `https://` URI.
    let http = Request::get("/").body(Body::empty()).unwrap();
    let response = app.clone().oneshot(http).await.unwrap();
    let cookie = set_cookie_header(&response);
    assert!(cookie.contains("pt_session="), "{cookie}");
    assert!(!cookie.contains("Secure"), "{cookie}");

    let spoofed = Request::get("/")
        .header("x-forwarded-proto", "https")
        .header("x-pawtrace-https", "1")
        .body(Body::empty())
        .unwrap();
    let response = app.oneshot(spoofed).await.unwrap();
    let cookie = set_cookie_header(&response);
    assert!(
        !cookie.contains("Secure"),
        "a client header does not make the cookie Secure: {cookie}"
    );
}

#[tokio::test]
async fn a_cross_site_login_does_not_set_a_cookie() {
    let app = router(&seeded().await);
    let request = Request::post("/login")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(header::HOST, "127.0.0.1")
        .header(header::ORIGIN, "https://evil.example")
        .header("sec-fetch-site", "cross-site")
        .body(Body::from(
            "email=maya%40pawtrace.demo&password=demo-shopper",
        ))
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert!(response.headers().get(header::SET_COOKIE).is_none());
}

fn set_cookie_header(response: &axum::response::Response) -> String {
    response
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_owned()
}

async fn redirect(app: &axum::Router, uri: &str) -> (StatusCode, String) {
    redirect_of(app, uri, Some(&format!("pt_session={VISITOR}"))).await
}

async fn redirect_of(app: &axum::Router, uri: &str, cookie: Option<&str>) -> (StatusCode, String) {
    let mut request = Request::get(uri);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let location = response
        .headers()
        .get(header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    (status, location)
}

async fn post_login(app: &axum::Router, uri: &str, body: &str) -> (StatusCode, String) {
    let (status, _, location) = post_login_raw(app, uri, body, false).await;
    (status, location)
}

async fn post_login_body(
    app: &axum::Router,
    uri: &str,
    body: &str,
    datastar: bool,
) -> (StatusCode, String) {
    let (status, text, _) = post_login_raw(app, uri, body, datastar).await;
    (status, text)
}

async fn post_login_raw(
    app: &axum::Router,
    uri: &str,
    body: &str,
    datastar: bool,
) -> (StatusCode, String, String) {
    let mut request = Request::post(uri);
    request = request
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(header::HOST, "127.0.0.1")
        .header(header::ORIGIN, "http://127.0.0.1")
        .header("sec-fetch-site", "same-origin");
    if datastar {
        request = request.header("datastar-request", "true");
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::from(body.to_owned())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let location = response
        .headers()
        .get(header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        String::from_utf8_lossy(&bytes).into_owned(),
        location,
    )
}

#[tokio::test]
async fn the_favicon_is_served_and_every_surface_links_it() {
    let app = router(&seeded().await);
    let (_, shop) = get(&app, "/products").await;
    let svg = shop
        .split("rel=\"icon\" href=\"")
        .filter_map(|rest| rest.split('"').next())
        .find(|href| href.ends_with(".svg"))
        .unwrap_or_else(|| panic!("the shop links no SVG icon: {shop}"))
        .to_owned();
    assert!(shop.contains(r#"rel="icon" href="/favicon.ico""#), "{shop}");

    for (uri, content_type, bytes) in [
        ("/favicon.ico", "image/x-icon", pawtrace_web::FAVICON_ICO),
        (svg.as_str(), "image/svg+xml", pawtrace_web::FAVICON_SVG),
    ] {
        let response = app
            .clone()
            .oneshot(Request::get(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{uri}");
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            content_type,
            "{uri}"
        );
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(&body[..], bytes, "{uri}");
    }

    let mut surfaces = vec!["/admin/orders", "/login", "/admin/login"];
    if cfg!(debug_assertions) {
        surfaces.extend(["/_triad", "/_triad/tour"]);
    }
    for uri in surfaces {
        let (status, html) = get(&app, uri).await;
        assert_eq!(status, StatusCode::OK, "{uri}");
        assert!(
            html.contains(r#"rel="icon" href="/favicon.ico""#),
            "{uri} links no favicon: {html}"
        );
    }
}
