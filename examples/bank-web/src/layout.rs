//! The page shell and the home page.

use axum::Router;
use axum::response::{Html, IntoResponse, Redirect};
use axum::routing::get;
use triad_web::prelude::*;

/// Navigation and a main column around `content`.
pub fn shell(content: Markup) -> Markup {
    html! {
        header.top { a href="/" { "triad bank" } }
        main { (content) }
    }
}

/// `/` and `/accounts/new` (mints an id and redirects to the new account's page).
pub fn routes() -> Router {
    Router::new()
        .route("/", get(home))
        .route("/accounts/new", get(new_account))
}

async fn home() -> impl IntoResponse {
    Html(
        page(
            "triad bank",
            shell(html! {
                h1 { "triad bank" }
                p { "A server-rendered app over the bank example: every form is a command." }
                p { a.button href="/accounts/new" { "Open a new account" } }
            }),
        )
        .into_string(),
    )
}

/// Ids are minted at the edge, never in `decide`.
async fn new_account() -> Redirect {
    Redirect::to(&format!("/accounts/{}", uuid::Uuid::now_v7()))
}
