//! `timeline`: what happened, newest last, with times.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::Component;
use triad_web::maud::{Markup, html};

use super::Tone;

/// One entry.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TimelineItem {
    /// What happened.
    pub title: String,
    /// A second line (the event's name, a reason).
    pub detail: Option<String>,
    /// When, already formatted.
    pub at: String,
    /// Ok, bad, info.
    pub tone: Tone,
}

/// A timeline.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TimelineProps {
    /// Entries, oldest first.
    pub items: Vec<TimelineItem>,
}

/// Renders an ordered list.
#[must_use]
pub fn timeline(props: &TimelineProps) -> Markup {
    html! {
        ol.timeline {
            @for item in &props.items {
                li class=(format!("timeline-item {}", item.tone.class())) {
                    span.timeline-dot aria-hidden="true" {}
                    span.timeline-title { (item.title) }
                    time.timeline-at { (item.at) }
                    @if let Some(detail) = &item.detail { span.timeline-detail { (detail) } }
                }
            }
        }
    }
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<TimelineProps> {
    let item = |title: &str, detail: &str, at: &str, tone| TimelineItem {
        title: title.into(),
        detail: Some(detail.into()),
        at: at.into(),
        tone,
    };
    Component::new("timeline", timeline)
        .group("Shop")
        .notes("An `<ol>`, oldest first. The dot's colour repeats the title's meaning; the title says it in words.")
        .example("paid", TimelineProps { items: vec![
            item("Order placed", "Order.Placed", "Dec 5, 14:05", Tone::Info),
            item("Card authorized", "Payment.Authorized", "Dec 5, 14:05", Tone::Ok),
            item("Paid", "Order.Paid", "Dec 5, 14:05", Tone::Ok),
        ] })
        .example("declined", TimelineProps { items: vec![
            item("Order placed", "Order.Placed", "Dec 5, 14:05", Tone::Info),
            item("Card declined", "Payment.Declined: insufficient funds", "Dec 5, 14:05", Tone::Bad),
            item("Cancelled, cart reopened", "Order.Cancelled", "Dec 5, 14:05", Tone::Bad),
        ] })
}
