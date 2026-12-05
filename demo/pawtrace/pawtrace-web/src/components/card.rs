//! `card`: a surface that groups related content. Admin panels are cards with a header.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::Component;
use triad_web::maud::{Markup, html};

/// A card.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CardProps {
    /// Header title (an `h2`), if the card has a header.
    pub title: Option<String>,
    /// Id of the title, so the section is labelled by it.
    pub title_id: Option<String>,
    /// Text at the right of the header ("Posted automatically").
    pub aside: Option<String>,
    /// A link at the right of the header.
    pub action: Option<(String, String)>,
    /// Lifts on hover (clickable cards).
    pub interactive: bool,
    /// No padding inside the body (tables run edge to edge).
    pub flush: bool,
    /// Body text, for the gallery. Pages pass markup to [`card_with`].
    pub body: String,
}

impl CardProps {
    /// A card titled `title`, labelled by an `h2` with id `id`.
    #[must_use]
    pub fn titled(title: impl Into<String>, id: impl Into<String>) -> Self {
        Self {
            title: Some(title.into()),
            title_id: Some(id.into()),
            ..Self::default()
        }
    }

    /// The same card with a header link.
    #[must_use]
    pub fn action(mut self, label: impl Into<String>, href: impl Into<String>) -> Self {
        self.action = Some((label.into(), href.into()));
        self
    }

    /// The same card with header text on the right.
    #[must_use]
    pub fn aside(mut self, text: impl Into<String>) -> Self {
        self.aside = Some(text.into());
        self
    }

    /// No body padding.
    #[must_use]
    pub fn flush(mut self) -> Self {
        self.flush = true;
        self
    }
}

/// The card around `body`. `header_extra` goes at the right of the header (a badge, a toggle).
#[must_use]
pub fn card_with(props: &CardProps, header_extra: Option<Markup>, body: Markup) -> Markup {
    let class = if props.interactive {
        "card card-lift"
    } else {
        "card"
    };
    html! {
        section class=(class) aria-labelledby=[props.title_id.as_deref()] {
            @if let Some(title) = &props.title {
                header.card-header {
                    h2.card-title id=[props.title_id.as_deref()] { (title) }
                    @if props.aside.is_some() || props.action.is_some() || header_extra.is_some() {
                        div.card-header-extra {
                            @if let Some(extra) = &header_extra { (extra) }
                            @if let Some(aside) = &props.aside { span.card-aside { (aside) } }
                            @if let Some((label, href)) = &props.action { a.link.link-subtle href=(href) { (label) } }
                        }
                    }
                }
            }
            div.card-body.card-flush[props.flush] { (body) }
        }
    }
}

/// Renders the card with its `body` text.
#[must_use]
pub fn card(props: &CardProps) -> Markup {
    card_with(props, None, html! { p.muted { (props.body) } })
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<CardProps> {
    Component::new("card", card)
        .group("Layout")
        .notes("A titled card is a `section` labelled by its `h2`. Pages call `card_with(props, extra, body)` to put any markup inside.")
        .example("plain", CardProps { body: "Most orders arrive in 2 days across BC and Alberta.".into(), ..CardProps::default() })
        .example("header", CardProps { body: "Pending payout lands Mon, Dec 7.".into(), ..CardProps::titled("Cash and tax", "cash-h").aside("Posted automatically") })
        .example("action", CardProps { body: "PO-2306 · Northwood Pet Supply".into(), ..CardProps::titled("Purchase orders", "po-h").action("View all", "/admin/purchase-orders") })
        .example("interactive", CardProps { interactive: true, body: "Hover me: I lift.".into(), ..CardProps::default() })
}
