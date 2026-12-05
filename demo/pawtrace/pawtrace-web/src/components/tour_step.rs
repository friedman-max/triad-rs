//! `tour_step`: one step of a guided tour: what happens, where in the flow, and the code.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::Component;
use triad_web::maud::{Markup, html};
use triad_web::teach::Stage;

use super::code_block::{CodeBlockProps, code_block};

/// A tour step.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TourStepProps {
    /// Its place in the journey, from 1.
    pub number: u32,
    /// What happens, in a few words.
    pub title: String,
    /// Paragraphs. Text between backticks is set as code.
    pub body: Vec<String>,
    /// Ids of the flow stages this step is in (`command`, `decide`, `log`, `process`, …).
    pub stages: Vec<String>,
    /// The code that does it.
    pub code: Vec<CodeBlockProps>,
    /// `(label, href)`: where to try it or see it. They open at the top level, out of any frame.
    pub links: Vec<(String, String)>,
}

/// Text with `backticks` as `code` elements.
#[must_use]
pub fn prose(text: &str) -> Markup {
    html! {
        @for (index, part) in text.split('`').enumerate() {
            @if index % 2 == 1 { code { (part) } } @else { (part) }
        }
    }
}

/// Renders the step: the explanation beside its code.
#[must_use]
pub fn tour_step(props: &TourStepProps) -> Markup {
    let heading = format!("tour-step-{}", props.number);
    let stages: Vec<Stage> = props
        .stages
        .iter()
        .filter_map(|id| Stage::from_id(id))
        .collect();
    html! {
        section.tour-step aria-labelledby=(heading) {
            div.tour-step-text {
                p.tour-step-number { "Step " (props.number) }
                h2.tour-step-title id=(heading) { (props.title) }
                @if !stages.is_empty() {
                    ol.tour-stages aria-label="Where this happens in the flow" {
                        @for stage in &stages { li.tour-stage { (stage.title()) } }
                    }
                }
                @for paragraph in &props.body { p { (prose(paragraph)) } }
                @if !props.links.is_empty() {
                    ul.tour-links {
                        @for (label, href) in &props.links { li { a.link href=(href) target="_top" { (label) } } }
                    }
                }
            }
            div.tour-step-code {
                @for block in &props.code { (code_block(block)) }
            }
        }
    }
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<TourStepProps> {
    Component::new("tour_step", tour_step)
        .group("Tour")
        .notes("One step of a journey: the explanation, the flow stages it touches, links to try it, and its real code beside it.")
        .example(
            "with_code",
            TourStepProps {
                number: 2,
                title: "The cart decides".into(),
                body: vec![
                    "`Cart.AddItem` runs `decide` against the cart's state, rebuilt from its events. It returns an `ItemAdded` event or an error, and touches nothing else.".into(),
                ],
                stages: vec!["command".into(), "decide".into(), "log".into()],
                code: vec![CodeBlockProps::new(
                    "Cart.AddItem decides",
                    "demo/pawtrace/pawtrace/src/cart.rs",
                    ".decide(|cart, input| {\n    open_only(cart)?;\n    Ok(ItemAdded { sku: input.sku.clone(), qty: input.qty })\n})",
                )],
                links: vec![("Try it on a product page".into(), "/products/SKU-1042".into())],
            },
        )
        .example(
            "text_only",
            TourStepProps {
                number: 1,
                title: "A form posts a command".into(),
                body: vec!["Nothing writes state directly: the form's fields become the command's input.".into()],
                stages: vec!["request".into()],
                code: vec![],
                links: vec![],
            },
        )
}
