//! `code_block`: a piece of the app's own Rust, highlighted, with the file it came from.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::Component;
use triad_web::maud::{Markup, html};
use triad_web::teach;

/// A code block.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CodeBlockProps {
    /// What the code does, in a few words.
    pub title: String,
    /// The file, from the repository root.
    pub file: String,
    /// The code, already dedented.
    pub code: String,
}

impl CodeBlockProps {
    /// A block titled `title` showing `code` from `file`.
    #[must_use]
    pub fn new(title: impl Into<String>, file: impl Into<String>, code: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            file: file.into(),
            code: code.into(),
        }
    }
}

/// Renders the block. The `pre` is focusable so a keyboard can scroll a long line.
#[must_use]
pub fn code_block(props: &CodeBlockProps) -> Markup {
    html! {
        figure.code-block {
            figcaption.code-caption {
                span.code-title { (props.title) }
                code.code-file { (props.file) }
            }
            pre.code tabindex="0" aria-label=(props.title) { code { (teach::rust(&props.code)) } }
        }
    }
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<CodeBlockProps> {
    Component::new("code_block", code_block)
        .group("Tour")
        .notes("Real code from the app, taken between `// region:` markers so it cannot drift. Dark in both themes, like the inspector.")
        .example(
            "decide",
            CodeBlockProps::new(
                "Cart.AddItem decides",
                "demo/pawtrace/pawtrace/src/cart.rs",
                ".decide(|cart, input| {\n    open_only(cart)?;\n    if input.qty == 0 {\n        return Err(CartError::InvalidQuantity);\n    }\n    Ok(ItemAdded { sku: input.sku.clone(), qty: input.qty })\n})",
            ),
        )
        .example(
            "process",
            CodeBlockProps::new(
                "The stock process reacts",
                "demo/pawtrace/pawtrace/src/processes.rs",
                "// An item added to a cart asks the product to hold it.\n.on::<ItemAdded, _>(|e, ctx| {\n    vec![ctx.send::<Product, Reserve>(e.sku.clone(), Reserve { cart_id: ctx.stream_id().to_owned(), qty: e.qty })]\n})",
            ),
        )
}
