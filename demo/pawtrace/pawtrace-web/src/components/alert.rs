//! `alert`: a message about the page. As a toast it floats and fades out on its own.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::Component;
use triad_web::maud::{Markup, html};

use super::Tone;
use super::icon::{Icon, svg};

/// Inline in the flow, or floating.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum AlertKind {
    /// In the page flow.
    #[default]
    Inline,
    /// Floating at the bottom right, gone after a few seconds (CSS only), dismissible.
    Toast,
}

/// An alert.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AlertProps {
    /// First line, bold.
    pub title: String,
    /// Detail.
    pub body: Option<String>,
    /// Ok, warn, bad or info.
    pub tone: Tone,
    /// Inline or toast.
    pub kind: AlertKind,
    /// A link after the text ("View cart").
    pub action: Option<(String, String)>,
    /// Shows a close button (sets a local signal; no server call).
    pub dismissible: bool,
}

fn icon_for(tone: Tone) -> Icon {
    match tone {
        Tone::Ok => Icon::Check,
        Tone::Warn | Tone::Bad => Icon::Alert,
        _ => Icon::Info,
    }
}

/// Renders the alert. Errors use `role="alert"`; the rest `role="status"`.
#[must_use]
pub fn alert(props: &AlertProps) -> Markup {
    let role = if props.tone == Tone::Bad {
        "alert"
    } else {
        "status"
    };
    let kind = match props.kind {
        AlertKind::Inline => "alert",
        AlertKind::Toast => "alert toast",
    };
    html! {
        div class=(format!("{kind} {}", props.tone.class())) role=(role)
            data-signals:_gone=[props.dismissible.then_some("false")]
            data-show=[props.dismissible.then_some("!$_gone")] {
            span.alert-icon { (svg(icon_for(props.tone), 18)) }
            span.alert-text {
                strong { (props.title) }
                @if let Some(body) = &props.body { span { (body) } }
                @if let Some((label, href)) = &props.action { a.link href=(href) { (label) } }
            }
            @if props.dismissible {
                button.icon-button type="button" aria-label="Dismiss" data-on:click="$_gone = true" { (svg(Icon::Close, 16)) }
            }
        }
    }
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<AlertProps> {
    Component::new("alert", alert)
        .group("Feedback")
        .notes("Errors are `role=alert`, everything else `role=status`. A toast fades in, waits and fades out in CSS; the close button only sets a local signal.")
        .example("info", AlertProps { title: "Demo store".into(), body: Some("No real orders are placed or charged.".into()), tone: Tone::Info, ..AlertProps::default() })
        .example("success", AlertProps { title: "Added to cart".into(), body: Some("Trailhead Salmon Kibble, 12 kg".into()), tone: Tone::Ok, action: Some(("View cart".into(), "/cart".into())), ..AlertProps::default() })
        .example("warning", AlertProps { title: "Only 3 left".into(), body: Some("2 more are reserved in other carts.".into()), tone: Tone::Warn, ..AlertProps::default() })
        .example("error", AlertProps { title: "Card declined".into(), body: Some("Your cart is untouched. Try another card.".into()), tone: Tone::Bad, ..AlertProps::default() })
        .example("toast", AlertProps { title: "Purchase order drafted".into(), body: Some("PO-2306 · Northwood Pet Supply".into()), tone: Tone::Ok, kind: AlertKind::Toast, dismissible: true, ..AlertProps::default() })
}
