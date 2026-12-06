//! `input`: a text-like input. Wrap it in a `form_field` for its label.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::Component;
use triad_web::maud::{Markup, html};

/// The `type` of the input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[allow(missing_docs)]
pub enum InputKind {
    #[default]
    Text,
    Email,
    Number,
    Search,
    Tel,
    Date,
    /// A password. The value is not echoed.
    Password,
    /// A `<textarea>`: notes and other text of more than one line.
    Multiline,
}

impl InputKind {
    fn as_str(self) -> &'static str {
        match self {
            InputKind::Text => "text",
            InputKind::Email => "email",
            InputKind::Number => "number",
            InputKind::Search => "search",
            InputKind::Tel => "tel",
            InputKind::Date => "date",
            InputKind::Password => "password",
            InputKind::Multiline => "textarea",
        }
    }
}

/// An input.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct InputProps {
    /// Form field name: a command field.
    pub name: String,
    /// Element id, so a `<label for>` can point at it. Defaults to the name.
    pub id: Option<String>,
    /// `type`.
    pub kind: InputKind,
    /// Current value.
    pub value: Option<String>,
    /// Example text. Never a replacement for a label.
    pub placeholder: Option<String>,
    /// Must be filled in.
    pub required: bool,
    /// Cannot be edited now.
    pub disabled: bool,
    /// The value was rejected: `aria-invalid`.
    pub invalid: bool,
    /// Smallest number allowed.
    pub min: Option<i64>,
    /// Largest number allowed.
    pub max: Option<i64>,
    /// Browser autofill hint (`email`, `postal-code`, `cc-number`).
    pub autocomplete: Option<String>,
    /// Ids of the hint and error that describe it.
    pub described_by: Option<String>,
    /// A label for an input that has no visible one (a search box with an icon).
    pub aria_label: Option<String>,
    /// Hint for mobile keyboards (`numeric`).
    pub inputmode: Option<String>,
    /// Focus this field when the page loads. One per page, on the first field of a form.
    #[serde(default)]
    pub autofocus: bool,
}

impl InputProps {
    /// A text input for command field `name`.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    /// The element id.
    #[must_use]
    pub fn dom_id(&self) -> String {
        self.id.clone().unwrap_or_else(|| self.name.clone())
    }
}

/// Renders the input.
#[must_use]
pub fn input(props: &InputProps) -> Markup {
    if props.kind == InputKind::Multiline {
        return html! {
            textarea.input.input-multiline id=(props.dom_id()) name=(props.name) rows="3"
                placeholder=[props.placeholder.as_deref()]
                required[props.required] disabled[props.disabled]
                aria-invalid=[props.invalid.then_some("true")]
                aria-describedby=[props.described_by.as_deref()]
                aria-label=[props.aria_label.as_deref()] { (props.value.as_deref().unwrap_or_default()) }
        };
    }
    html! {
        input.input id=(props.dom_id()) name=(props.name) type=(props.kind.as_str())
            value=[props.value.as_deref()] placeholder=[props.placeholder.as_deref()]
            required[props.required] disabled[props.disabled]
            aria-invalid=[props.invalid.then_some("true")]
            min=[props.min] max=[props.max]
            autocomplete=[props.autocomplete.as_deref()]
            inputmode=[props.inputmode.as_deref()]
            aria-describedby=[props.described_by.as_deref()]
            aria-label=[props.aria_label.as_deref()]
            autofocus[props.autofocus];
    }
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<InputProps> {
    Component::new("input", input)
        .group("Forms")
        .notes("A bare input. In a form, wrap it in `form_field`, which adds the label, hint and error. The name is the command field it fills.")
        .example("text", InputProps { name: "name".into(), aria_label: Some("Full name".into()), value: Some("Maya Chen".into()), autocomplete: Some("name".into()), ..InputProps::default() })
        .example("email", InputProps { name: "email".into(), kind: InputKind::Email, aria_label: Some("Email".into()), placeholder: Some("you@example.com".into()), ..InputProps::default() })
        .example("number", InputProps { name: "quantity".into(), kind: InputKind::Number, aria_label: Some("Quantity".into()), value: Some("1".into()), min: Some(1), max: Some(10), ..InputProps::default() })
        .example("search", InputProps { name: "q".into(), kind: InputKind::Search, aria_label: Some("Search products".into()), placeholder: Some("Search 4,200 products".into()), ..InputProps::default() })
        .example("multiline", InputProps { name: "body".into(), kind: InputKind::Multiline, aria_label: Some("Note".into()), placeholder: Some("What did you talk about?".into()), ..InputProps::default() })
        .example("invalid", InputProps { name: "postal_code".into(), aria_label: Some("Postal code".into()), value: Some("V5K".into()), invalid: true, ..InputProps::default() })
        .example("disabled", InputProps { name: "card".into(), aria_label: Some("Card number".into()), value: Some("4242 4242 4242 4242".into()), disabled: true, ..InputProps::default() })
}
