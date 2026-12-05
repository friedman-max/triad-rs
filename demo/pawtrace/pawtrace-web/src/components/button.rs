//! `button`: one action. A link styled as a button when it navigates.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::{Component, Layout};
use triad_web::maud::{Markup, html};

use super::Size;
use super::icon::{Icon, svg};

/// How much the button asks for attention.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum ButtonVariant {
    /// The one main action on a screen.
    #[default]
    Primary,
    /// A strong action that is not the main one (Add to cart on a card).
    Dark,
    /// Everything else.
    Secondary,
    /// Quiet, inside toolbars and tables.
    Ghost,
    /// Destroys or cancels something.
    Danger,
}

/// Whether the button can be pressed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum ButtonState {
    /// Ready.
    #[default]
    Idle,
    /// Not available now.
    Disabled,
    /// Waiting for the server. Keeps its width and sets `aria-busy`.
    Loading,
}

/// `type` of a `<button>`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum ButtonKind {
    /// Submits its form.
    #[default]
    Submit,
    /// Does nothing by itself (Datastar attributes add behaviour).
    Button,
}

/// What a button shows and does.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ButtonProps {
    /// Visible label.
    pub label: String,
    /// Look.
    pub variant: ButtonVariant,
    /// Height and padding.
    pub size: Size,
    /// Idle, disabled or loading.
    pub state: ButtonState,
    /// Icon after the label.
    pub icon: Option<Icon>,
    /// Navigates instead of submitting: rendered as `<a>`.
    pub href: Option<String>,
    /// `<button type>`.
    pub kind: ButtonKind,
    /// Stretch to the container's width.
    pub full_width: bool,
    /// A Datastar signal expression that is true while a request runs (from
    /// `triad_web::busy(&form)`): disables the button and sets `aria-busy` meanwhile.
    pub busy_signal: Option<String>,
    /// An accessible name, when the label alone is not enough (an icon-only button).
    pub aria_label: Option<String>,
}

impl ButtonProps {
    /// A primary submit button with this label.
    #[must_use]
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            ..Self::default()
        }
    }

    /// The same button with another variant.
    #[must_use]
    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    /// The same button at another size.
    #[must_use]
    pub fn size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }

    /// A link that looks like this button.
    #[must_use]
    pub fn href(mut self, href: impl Into<String>) -> Self {
        self.href = Some(href.into());
        self
    }

    /// An icon after the label.
    #[must_use]
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Disabled and busy while `signal` is true.
    #[must_use]
    pub fn busy(mut self, signal: impl Into<String>) -> Self {
        self.busy_signal = Some(signal.into());
        self
    }

    /// Full width.
    #[must_use]
    pub fn wide(mut self) -> Self {
        self.full_width = true;
        self
    }

    /// `type="button"`.
    #[must_use]
    pub fn plain(mut self) -> Self {
        self.kind = ButtonKind::Button;
        self
    }

    /// The same button in another state.
    #[must_use]
    pub fn state(mut self, state: ButtonState) -> Self {
        self.state = state;
        self
    }
}

fn class(props: &ButtonProps) -> String {
    let variant = match props.variant {
        ButtonVariant::Primary => "btn-primary",
        ButtonVariant::Dark => "btn-dark",
        ButtonVariant::Secondary => "btn-secondary",
        ButtonVariant::Ghost => "btn-ghost",
        ButtonVariant::Danger => "btn-danger",
    };
    let size = match props.size {
        Size::Sm => "btn-sm",
        Size::Md => "btn-md",
        Size::Lg => "btn-lg",
    };
    let mut class = format!("btn {variant} {size}");
    if props.full_width {
        class.push_str(" btn-block");
    }
    class
}

/// Renders a button, or a link styled as one when `href` is set.
#[must_use]
pub fn button(props: &ButtonProps) -> Markup {
    let loading = props.state == ButtonState::Loading;
    let disabled = props.state != ButtonState::Idle;
    let inner = html! {
        @if loading { span.btn-spinner aria-hidden="true" {} }
        span.btn-label { (props.label) }
        @if let Some(icon) = props.icon { (svg(icon, 18)) }
    };
    match &props.href {
        Some(href) if !disabled => html! {
            a class=(class(props)) href=(href) aria-label=[props.aria_label.as_deref()] { (inner) }
        },
        _ => {
            let kind = match props.kind {
                ButtonKind::Submit => "submit",
                ButtonKind::Button => "button",
            };
            html! {
                button class=(class(props)) type=(kind) disabled[disabled]
                    aria-busy=[loading.then_some("true")]
                    aria-label=[props.aria_label.as_deref()]
                    data-attr:disabled=[props.busy_signal.as_deref()]
                    data-attr:aria-busy=[props.busy_signal.as_deref()] { (inner) }
            }
        }
    }
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<ButtonProps> {
    Component::new("button", button)
        .group("Base")
        .layout(Layout::Centered)
        .notes(
            "One primary action per screen. Loading keeps the width, shows a spinner and sets \
             `aria-busy`. Inside a command form, pass `triad_web::busy(&form)` as `busy_signal` \
             so the button disables itself while the command runs.",
        )
        .example(
            "primary",
            ButtonProps::new("Shop best sellers")
                .icon(Icon::ArrowRight)
                .size(Size::Lg),
        )
        .example(
            "dark",
            ButtonProps::new("Add to cart").variant(ButtonVariant::Dark),
        )
        .example(
            "secondary",
            ButtonProps::new("See how it's built").variant(ButtonVariant::Secondary),
        )
        .example(
            "ghost",
            ButtonProps::new("Clear filters")
                .variant(ButtonVariant::Ghost)
                .size(Size::Sm),
        )
        .example(
            "danger",
            ButtonProps::new("Cancel order").variant(ButtonVariant::Danger),
        )
        .example(
            "disabled",
            ButtonProps::new("Add to cart").state(ButtonState::Disabled),
        )
        .example(
            "loading",
            ButtonProps::new("Placing order").state(ButtonState::Loading),
        )
        .example(
            "link",
            ButtonProps::new("View cart")
                .variant(ButtonVariant::Secondary)
                .href("/cart"),
        )
}
