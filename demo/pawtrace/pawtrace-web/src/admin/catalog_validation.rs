//! Cross-stream references are checked at the adapter boundary. Product's pure decisions
//! validate its own fields; this gate loads the chosen supplier and optional parent SKU.

use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::http::{Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use pawtrace::product::Product;
use pawtrace::supplier::Supplier;
use std::collections::BTreeMap;
use triad_http::Shared;
use triad_runtime::Store;
use triad_web::CommandForm;
use triad_web::maud::html;

pub(crate) async fn validate<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    let product_path = path
        .strip_prefix(super::forms::PRODUCTS)
        .or_else(|| path.strip_prefix(super::forms::STOCK));
    let Some((sku, command)) = product_path
        .and_then(|p| p.strip_prefix('/'))
        .and_then(|p| p.split_once("/commands/"))
    else {
        return next.run(request).await;
    };
    if request.method() != Method::POST || !matches!(command, "List" | "EditListing") {
        return next.run(request).await;
    }
    if crate::identity::staff_authorize(&["admin"])(request.headers()).is_err() {
        return StatusCode::FORBIDDEN.into_response();
    }
    let sku = sku.to_owned();
    let command = command.to_owned();
    let (parts, body) = request.into_parts();
    let Ok(bytes) = to_bytes(body, 64 * 1024).await else {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    };
    let Ok(fields) = serde_urlencoded::from_bytes::<BTreeMap<String, String>>(&bytes) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let supplier = fields
        .get("supplier_id")
        .map(|s| s.trim().to_owned())
        .unwrap_or_default();
    let parent = fields
        .get("variant_of")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());
    let error = if !runtime
        .load::<Supplier>(&supplier)
        .await
        .is_ok_and(|s| s.state.registered)
    {
        // The same words as `Product.List`'s `rejects` for these codes.
        Some("Pick one of the registered suppliers.")
    } else if let Some(parent) = parent {
        if parent == sku
            || !runtime
                .load::<Product>(&parent.to_owned())
                .await
                .is_ok_and(|p| p.state.listed && !p.state.archived && p.state.variant_of.is_none())
        {
            Some("Leave it blank, or name an existing SKU such as SKU-1042.")
        } else {
            None
        }
    } else {
        None
    };
    if let Some(message) = error {
        let view = match fields.get("_triad_view").map(String::as_str) {
            Some("created") => "created",
            Some("listing") => "listing",
            Some("stock") => "stock",
            _ => "",
        };
        let form = CommandForm::new::<Product>(&sku, &command).view(view);
        return crate::shell::patch(
            &html! { p id=(form.error_id()) class="triad-error" role="alert" aria-live="polite" { (message) } },
        );
    }
    next.run(Request::from_parts(parts, Body::from(bytes)))
        .await
}
