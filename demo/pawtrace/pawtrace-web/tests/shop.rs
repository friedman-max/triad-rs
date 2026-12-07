//! The shop, one test per page, over a seeded store. Each page also stays under the weight
//! budget (HTML + CSS, gzipped).

mod support;

use axum::http::StatusCode;
use support::{
    VISITOR, assert_light, get, get_themed, live_streams, open_live, post, read_until, router,
    seeded, settle,
};
use tower::ServiceExt as _;

#[tokio::test]
async fn every_form_matches_the_model() {
    pawtrace_web::web(seeded().await).assert_forms();
}

#[tokio::test]
async fn home_lists_categories_best_sellers_and_the_catalog() {
    let app = router(&seeded().await);
    let (status, html) = get(&app, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Shop by pet"));
    assert!(html.contains("Best sellers"));
    assert!(html.contains("Trailhead Salmon Kibble"));
    assert!(html.contains(r#"href="/products/dog""#));
    assert_light("/", &html);
}

#[tokio::test]
async fn a_category_lists_only_its_products_and_sorts() {
    let app = router(&seeded().await);
    let (status, html) = get(&app, "/products/dog?sort=price_asc").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Trailhead Salmon Kibble"));
    assert!(
        !html.contains("Feather Wand Teaser"),
        "a cat toy is not in Dog"
    );
    assert!(html.contains(r#"value="price_asc" selected"#));
    assert_light("/products/dog", &html);
    assert!(
        html.contains(r#"href="/products/dog" aria-current="page""#),
        "the category nav item follows the path"
    );

    let (status, _) = get(&app, "/products/dragons").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn search_finds_by_name_and_says_when_nothing_matches() {
    let app = router(&seeded().await);
    let (status, html) = get(&app, "/search?q=kibble").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Trailhead Salmon Kibble"));
    assert!(!html.contains("Feather Wand Teaser"));
    assert_light("/search", &html);

    let (_, html) = get(&app, "/search?q=zzzz").await;
    assert!(html.contains("Nothing matches"));
}

#[tokio::test]
async fn a_product_shows_stock_and_adds_to_the_visitors_cart() {
    let app = router(&seeded().await);
    let (status, html) = get(&app, "/products/SKU-1042").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Trailhead Salmon Kibble"));
    assert!(html.contains(&format!("/cart/cart_{VISITOR}/commands/AddItem")));
    assert!(html.contains("Under the hood"));
    assert_light("/products/SKU-1042", &html);

    let (status, html) = get(&app, "/products/SKU-0000").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(html.contains("Product not found"));
}

#[tokio::test]
async fn the_cart_is_empty_then_holds_what_was_added() {
    let runtime = seeded().await;
    let app = router(&runtime);
    let (status, html) = get(&app, "/cart").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Your cart is empty"), "{html}");

    let (status, sse) = post(
        &app,
        &format!("/cart/cart_{VISITOR}/commands/AddItem"),
        "sku=SKU-1042&qty=2&_triad_key=k1&_triad_view=badge",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sse}");
    settle(&runtime).await;
    let (_, html) = get(&app, "/cart").await;
    assert!(html.contains("Trailhead Salmon Kibble"));
    assert!(html.contains("Check out"));
    assert_light("/cart", &html);
}

#[tokio::test]
async fn checkout_rejects_a_bad_postal_code_then_places_and_pays_the_order() {
    let runtime = seeded().await;
    let app = router(&runtime);
    let cart = format!("/cart/cart_{VISITOR}/commands");
    post(
        &app,
        &format!("{cart}/AddItem"),
        "sku=SKU-1042&qty=1&_triad_key=a",
    )
    .await;
    settle(&runtime).await;

    let (status, html) = get(&app, "/checkout").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains(r#"name="order_id""#));
    assert!(html.contains(r#"value="Express""#));
    assert_light("/checkout", &html);

    let form = |postal: &str, key: &str| {
        format!(
            "order_id=ord_test0001&customer_id=cus_{VISITOR}&name=Ada+Lovelace\
             &email=ada%40example.com&address=1+Main+St&city=Vancouver&postal_code={postal}\
             &delivery=Express&card_number=4242+4242+4242+4242&_triad_key={key}\
             &_triad_view=checkout"
        )
    };
    let (_, sse) = post(&app, &format!("{cart}/CheckOut"), &form("12345", "c1")).await;
    assert!(
        sse.contains("postal code"),
        "the rejection is patched in: {sse}"
    );

    let (status, sse) = post(&app, &format!("{cart}/CheckOut"), &form("V5L+3X2", "c2")).await;
    assert_eq!(status, StatusCode::OK, "{sse}");
    settle(&runtime).await;

    let (status, html) = get(&app, "/account/orders/ord_test0001").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Your order is paid"), "{html}");
    assert!(html.contains("Card ending 4242"));
    assert_light("/account/orders/ord_test0001", &html);

    let (_, html) = get(&app, "/account/orders").await;
    assert!(html.contains("ord_test0001"));
    assert_light("/account/orders", &html);
}

#[tokio::test]
async fn a_declined_seed_order_shows_why_it_was_cancelled() {
    let app = router(&seeded().await);
    let (status, html) = get(&app, "/admin/orders/ord_1010").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Cancelled"));
    assert!(html.contains("Payment.Declined"));
}

#[tokio::test]
async fn sign_up_rotates_the_session_and_keeps_the_account() {
    let app = router(&seeded().await);
    let (status, html) = get(&app, "/signup").await;
    assert_eq!(status, StatusCode::OK, "{html}");
    let request = axum::http::Request::post("/signup")
        .header(axum::http::header::COOKIE, format!("pt_session={VISITOR}"))
        .header(
            axum::http::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .header(axum::http::header::HOST, "127.0.0.1")
        .header(axum::http::header::ORIGIN, "http://127.0.0.1")
        .header("sec-fetch-site", "same-origin")
        .body(axum::body::Body::from(
            "name=Ada+Lovelace&email=ada.signup%40example.com&password=demo-shopper",
        ))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER, "{response:?}");
    let cookie = response
        .headers()
        .get(axum::http::header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    assert!(cookie.starts_with("pt_session="), "{cookie}");
    let token = cookie
        .split(';')
        .next()
        .unwrap()
        .trim_start_matches("pt_session=");
    assert_ne!(token, VISITOR, "login rotates the session token");
    let request = axum::http::Request::get("/account")
        .header(axum::http::header::COOKIE, format!("pt_session={token}"))
        .body(axum::body::Body::empty())
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    let bytes = http_body_util::BodyExt::collect(response.into_body())
        .await
        .unwrap()
        .to_bytes();
    let html = String::from_utf8_lossy(&bytes);
    assert!(html.contains("Log out"), "{html}");
}

#[tokio::test]
async fn order_history_is_empty_for_a_new_visitor() {
    let app = router(&seeded().await);
    let (status, html) = get(&app, "/account/orders").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("No orders yet"), "{html}");
}

/// The explorer's `<header class="top">`, from any page that renders the shared shell.
fn shell_header(html: &str) -> String {
    let start = html
        .find(r#"<header class="top">"#)
        .expect("the shell header");
    let end = start + html[start..].find("</header>").expect("end of header");
    html[start..end].to_owned()
}

/// A header with no tab marked current. Every tab, Components included, keeps its `hidden`.
fn same_tabs(header: &str) -> String {
    header.replace(r#" aria-current="page""#, "")
}

/// `/_triad` renders the Components tab hidden and its script reveals it once
/// `HEAD /_triad/components` answers. This is the explorer's header after that reveal.
fn revealed(explorer_header: &str) -> String {
    const HIDDEN: &str = r#"id="components-tab" hidden>"#;
    assert_eq!(
        explorer_header.matches(HIDDEN).count(),
        1,
        "the script reveals the Components tab: {explorer_header}"
    );
    explorer_header.replace(HIDDEN, r#"id="components-tab">"#)
}

#[tokio::test]
async fn the_guided_tour_follows_each_journey_through_real_code() {
    let app = router(&seeded().await);
    let (status, html) = get(&app, "/_triad/tour").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("How Pawtrace works"));
    assert!(
        html.contains("How this app works"),
        "the guide is part of the tour"
    );
    assert!(html.contains("id=\"guide\""));
    assert!(html.contains("id=\"tour\""));
    assert!(
        html.contains("aria-label=\"Explorer\""),
        "the tour uses the explorer nav"
    );
    // The same header as `/_triad`, from the same component, and the trail is Explorer / Tour.
    let (_, explorer) = get(&app, "/_triad").await;
    let (gallery, _) = get(&app, "/_triad/components").await;
    assert_eq!(gallery, StatusCode::OK, "Pawtrace serves the gallery");
    let tour_header = shell_header(&html);
    assert!(
        tour_header.contains(r#"id="components-tab">"#),
        "the tour shows the Components tab: {tour_header}"
    );
    assert!(!tour_header.contains(" hidden"), "{tour_header}");
    assert_eq!(
        same_tabs(&tour_header),
        same_tabs(&revealed(&shell_header(&explorer))),
        "the tour and the explorer share one header"
    );
    assert!(
        html.contains(r#"<nav class="crumbs" aria-label="Breadcrumb" id="crumbs"><a class="lk" href="/_triad/tour">Explorer</a><span class="sep" aria-hidden="true">/</span><span class="cur" aria-current="page">Tour</span></nav>"#),
        "the tour's trail is Explorer / Tour: {html}"
    );
    assert!(
        html.contains(r#"data-tab="guide" href="/_triad/tour" aria-current="page""#),
        "the Guide tab is the current page"
    );
    assert!(html.contains(">Storefront<"), "{html}");
    assert!(html.contains(">Back office<"), "{html}");
    assert!(
        !html.contains("shop-header"),
        "no storefront header: {html}"
    );
    assert!(
        !html.contains("shop-footer"),
        "no storefront footer: {html}"
    );
    assert_light("/_triad/tour", &html);

    let journeys = pawtrace_web::tour::journeys();
    assert!(
        journeys.contains(&("/_triad/tour/add-to-cart".to_owned(), "Add to cart")),
        "{journeys:?}"
    );
    for (path, title) in journeys {
        let (status, html) = get(&app, &path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert!(html.contains(r#"class="code-block""#), "{path} shows code");
        assert!(html.contains(r#"class="flow""#), "{path} draws the flow");
        assert!(
            html.contains(r#"<header class="top">"#),
            "{path} has the explorer header"
        );
        assert!(
            html.contains(&format!(r#"<nav class="crumbs" aria-label="Breadcrumb" id="crumbs"><a class="lk" href="/_triad/tour">Explorer</a><span class="sep" aria-hidden="true">/</span><a class="lk" href="/_triad/tour">Tour</a><span class="sep" aria-hidden="true">/</span><span class="cur" aria-current="page">{title}</span></nav>"#)),
            "{path}'s trail is Explorer / Tour / {title}: {html}"
        );
        assert_light(&path, &html);
    }

    // The seed has a declined order, so its journey links straight to a trace.
    let (_, html) = get(&app, "/_triad/tour/declined").await;
    assert!(html.contains("/_triad#trace="), "{html}");
    assert!(
        !html.contains("target=\"_top\""),
        "the tour is the page, not a frame"
    );

    // The walkthrough is the explorer, so it is not framed. The shop is not either.
    let policy = |uri| support::header_of(&app, uri, axum::http::header::CONTENT_SECURITY_POLICY);
    assert!(
        policy("/_triad/tour/declined")
            .await
            .unwrap()
            .contains("frame-ancestors 'none'")
    );
    assert!(
        policy("/")
            .await
            .unwrap()
            .contains("frame-ancestors 'none'")
    );

    let (status, _) = get(&app, "/_triad/tour/teleport").await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (_, html) = get(&app, "/products/SKU-1042").await;
    assert!(
        html.contains(r#"href="/_triad/tour/add-to-cart""#),
        "the drawer links the tour"
    );
}

#[tokio::test]
async fn the_tour_header_follows_the_theme_cookie() {
    let app = router(&seeded().await);
    let journey = "/_triad/tour/checkout";
    for (theme, path) in [
        ("dark", pawtrace_web::tour::TOUR),
        ("light", pawtrace_web::tour::TOUR),
        ("dark", journey),
        ("light", journey),
        ("system", journey),
    ] {
        let (status, html) = get_themed(&app, path, theme).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        // The page and the explorer header read the same attribute, so they cannot disagree.
        let wrapper = format!(r#"<div class="app" data-theme="{theme}"><style>"#);
        assert!(html.contains(&wrapper), "{theme} {path}: {html}");
        let shell = &html[html.find(&wrapper).unwrap()..];
        assert!(
            shell.contains(triad_http::SHELL_CSS),
            "{path} styles its header with the shell sheet"
        );
        assert!(
            shell.contains(r#"<div class="xchrome">"#),
            "the header sits inside the themed wrapper"
        );
    }
}

#[tokio::test]
async fn the_storefront_back_office_and_explorer_link_to_each_other() {
    let app = router(&seeded().await);

    let (status, shop) = get(&app, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        shop.contains(r#"href="/admin""#),
        "storefront links to the back office"
    );
    assert!(
        shop.contains(r#"href="/_triad""#),
        "storefront links to the explorer"
    );

    let (status, admin) = get(&app, "/admin").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        admin.contains(r#"href="/""#),
        "back office keeps the storefront link"
    );
    assert!(admin.contains(">View storefront<"));
    assert!(
        admin.contains(r#"href="/_triad""#),
        "back office links to the explorer"
    );
    assert!(admin.contains(">Explorer<"));

    let (status, explorer) = get(&app, "/_triad").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        explorer.contains(r#"href="/_triad/tour""#),
        "one guide entry, the walkthrough"
    );
    assert!(
        !explorer.contains("data-tab=\"tour\""),
        "no separate Tour tab"
    );
    assert!(explorer.contains(">Storefront<"));
    assert!(explorer.contains(r#"href="/""#));
    assert!(explorer.contains(">Back office<"));
    assert!(explorer.contains(r#"href="/admin""#));
    assert!(explorer.contains("/_triad/dashboard.js"));

    let (_, js) = get(&app, "/_triad/dashboard.js").await;
    assert!(
        js.contains("redirectWalkthrough"),
        "old #guide and #tour links redirect"
    );

    let response = {
        use tower::ServiceExt as _;
        app.clone()
            .oneshot(
                axum::http::Request::get("/_triad/x/guide")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap()
    };
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        response
            .headers()
            .get(axum::http::header::LOCATION)
            .and_then(|v| v.to_str().ok()),
        Some("/_triad/tour")
    );

    let (status, streams) = get(&app, "/_triad/x/streams").await;
    assert_eq!(status, StatusCode::OK);
    assert!(streams.contains("aria-label=\"Explorer\""));
    assert!(
        streams.contains(r#"href="/_triad/tour""#),
        "guide points at the walkthrough"
    );
    assert!(streams.contains(">Storefront<"));
    assert!(streams.contains(">Back office<"));
}

#[tokio::test]
async fn a_product_page_holds_one_live_stream_and_the_badge_updates_on_it() {
    let runtime = seeded().await;
    let app = router(&runtime);
    let (_, html) = get(&app, "/products/SKU-1042").await;
    let regions = html.matches("data-triad-live=").count();
    assert!(
        regions >= 2,
        "the cart badge and the stock are live: {regions}"
    );
    let streams = live_streams(&html);
    assert_eq!(
        streams.len(),
        1,
        "one connection for {regions} live regions: {streams:?}"
    );

    let cart = format!("cart_{VISITOR}");
    let badge = triad_web::named_view_id::<pawtrace::cart::Cart>(&cart, "badge");
    let stock = triad_web::query_element_id("ProductDetail", &[("sku", "SKU-1042")]);
    let mut body = open_live(&app, "/products/SKU-1042", &streams[0]).await;
    read_until(
        &mut body,
        &[&format!("id=\"{badge}\""), &format!("id=\"{stock}\"")],
    )
    .await;

    let (status, sse) = post(
        &app,
        &format!("/cart/{cart}/commands/AddItem"),
        "sku=SKU-1042&qty=2&_triad_key=k1",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sse}");
    let update = read_until(&mut body, &[&format!("id=\"{badge}\"")]).await;
    assert!(update.contains("data-version=\"1\""), "{update}");
}
