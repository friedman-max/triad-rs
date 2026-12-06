//! `WebApp::favicon`: the page links the icon and both files are served. The icon is registered
//! once per process, like the stylesheet, so this is its own test binary.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use bank::Account;
use http_body_util::BodyExt as _;
use tower::ServiceExt as _;
use triad_runtime::{MemoryStore, Runtime};
use triad_web::prelude::*;
use triad_web::{WebApp, assets};

const SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"/>"#;
const ICO: &[u8] = &[0, 0, 1, 0];

fn account(_: View<'_, Account>) -> Markup {
    html! { p { "account" } }
}

async fn fetch(app: &axum::Router, uri: &str) -> (StatusCode, Option<String>, Vec<u8>) {
    let response = app
        .clone()
        .oneshot(Request::get(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .map(|value| value.to_str().unwrap().to_owned());
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, content_type, body.to_vec())
}

#[tokio::test]
async fn the_page_links_the_favicon_and_both_files_are_served() {
    let runtime = Arc::new(Runtime::new(&bank::app(), MemoryStore::new()));
    let app = WebApp::new(runtime)
        .favicon(SVG, ICO)
        .feature(Feature::new(account))
        .build();
    let svg = assets::favicon_path().expect("registered");
    assert!(
        svg.starts_with("/_triad/web/icon-") && svg.ends_with(".svg"),
        "{svg}"
    );

    let (status, _, html) = fetch(&app, "/accounts/a1").await;
    assert_eq!(status, StatusCode::OK);
    let html = String::from_utf8(html).unwrap();
    assert!(
        html.contains(&format!(r#"rel="icon" href="{svg}""#)),
        "{html}"
    );
    assert!(html.contains(r#"rel="icon" href="/favicon.ico""#), "{html}");
    assert!(!html.contains("data:,"), "{html}");

    for (uri, content_type, bytes) in [
        (svg, "image/svg+xml", SVG),
        (assets::FAVICON_ICO_PATH, "image/x-icon", ICO),
    ] {
        let (status, served, body) = fetch(&app, uri).await;
        assert_eq!(status, StatusCode::OK, "{uri}");
        assert_eq!(served.as_deref(), Some(content_type), "{uri}");
        assert_eq!(body, bytes, "{uri}");
    }
}
