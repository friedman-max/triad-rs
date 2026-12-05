//! `order_steps`: where an order is, as a row of steps.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::Component;
use triad_web::maud::{Markup, html};

use super::icon::{Icon, svg};

/// The steps.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OrderStepsProps {
    /// Step names, in order.
    pub steps: Vec<String>,
    /// How many are done.
    pub done: usize,
    /// The next step failed (a declined card): it is drawn as stopped.
    pub failed: bool,
}

/// Renders an ordered list; the step in progress has `aria-current="step"`.
#[must_use]
pub fn order_steps(props: &OrderStepsProps) -> Markup {
    html! {
        ol.order-steps {
            @for (i, step) in props.steps.iter().enumerate() {
                @let state = if i < props.done { "done" } else if i == props.done { if props.failed { "failed" } else { "current" } } else { "todo" };
                li class=(format!("order-step step-{state}")) aria-current=[(i == props.done).then_some("step")] {
                    span.step-dot aria-hidden="true" {
                        @match state {
                            "done" => (svg(Icon::Check, 14)),
                            "failed" => (svg(Icon::Close, 14)),
                            _ => (i + 1),
                        }
                    }
                    span.step-label { (step) }
                    span.sr-only { @match state { "done" => " (done)", "failed" => " (stopped)", "current" => " (in progress)", _ => "" } }
                }
            }
        }
    }
}

fn steps() -> Vec<String> {
    ["Placed", "Paid", "Shipped", "Delivered"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect()
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<OrderStepsProps> {
    Component::new("order_steps", order_steps)
        .group("Shop")
        .notes("An `<ol>`. Done steps have a check, the current one `aria-current=step`, a failed one a cross and the words \"stopped\" for screen readers.")
        .example("paying", OrderStepsProps { steps: steps(), done: 1, failed: false })
        .example("shipped", OrderStepsProps { steps: steps(), done: 3, failed: false })
        .example("declined", OrderStepsProps { steps: steps(), done: 1, failed: true })
}
