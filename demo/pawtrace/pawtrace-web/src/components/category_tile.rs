//! `category_tile`: a big link to one category.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::{Component, Layout};
use triad_web::maud::{Markup, html};

use super::icon::{Icon, svg};

/// A category tile.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CategoryTileProps {
    /// Slug; links to `/products/{slug}`.
    pub slug: String,
    /// Label.
    pub label: String,
    /// Icon.
    pub icon: Icon,
    /// Products listed in it.
    pub count: usize,
}

/// Renders the tile.
#[must_use]
pub fn category_tile(props: &CategoryTileProps) -> Markup {
    html! {
        a.category-tile href=(format!("/products/{}", props.slug)) {
            span.category-icon aria-hidden="true" { (svg(props.icon, 28)) }
            span.category-label { (props.label) }
            span.category-count { (crate::format::plural(props.count as u64, "product", "products")) }
        }
    }
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<CategoryTileProps> {
    Component::new("category_tile", category_tile)
        .group("Shop")
        .layout(Layout::Centered)
        .notes("A link with an icon, a label and a count.")
        .example(
            "dog",
            CategoryTileProps {
                slug: "dog".into(),
                label: "Dog".into(),
                icon: Icon::Bone,
                count: 5,
            },
        )
        .example(
            "small_pets",
            CategoryTileProps {
                slug: "small-pets".into(),
                label: "Small pets".into(),
                icon: Icon::Small,
                count: 1,
            },
        )
}
