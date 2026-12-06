//! `form_field`: a label, a control, a hint and an error, wired for screen readers.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::Component;
use triad_web::maud::{Markup, html};

use super::input::{InputKind, InputProps, input};

/// A labelled text field.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FormFieldProps {
    /// Visible label.
    pub label: String,
    /// The input inside.
    pub input: InputProps,
    /// Help under the input.
    pub hint: Option<String>,
    /// Why the value was rejected.
    pub error: Option<String>,
}

impl FormFieldProps {
    /// A field labelled `label` for command field `name`.
    #[must_use]
    pub fn new(label: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            input: InputProps::new(name),
            hint: None,
            error: None,
        }
    }

    /// The same field with another input type.
    #[must_use]
    pub fn kind(mut self, kind: InputKind) -> Self {
        self.input.kind = kind;
        self
    }

    /// Required.
    #[must_use]
    pub fn required(mut self) -> Self {
        self.input.required = true;
        self
    }

    /// A starting value.
    #[must_use]
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.input.value = Some(value.into());
        self
    }

    /// A hint line.
    #[must_use]
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// The autofill hint.
    #[must_use]
    pub fn autocomplete(mut self, value: impl Into<String>) -> Self {
        self.input.autocomplete = Some(value.into());
        self
    }

    /// Focus this field on load.
    #[must_use]
    pub fn autofocus(mut self) -> Self {
        self.input.autofocus = true;
        self
    }

    /// An element id distinct from the name (two forms on one page).
    #[must_use]
    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.input.id = Some(id.into());
        self
    }
}

/// A label, any control, a hint and an error. Use it for selects and textareas too.
#[must_use]
pub fn field_with(
    label: &str,
    id: &str,
    required: bool,
    hint: Option<&str>,
    error: Option<&str>,
    control: Markup,
) -> Markup {
    html! {
        div.field.field-invalid[error.is_some()] {
            label.field-label for=(id) {
                (label)
                @if required { span.field-required aria-hidden="true" { " *" } }
            }
            (control)
            @if let Some(hint) = hint { p.field-hint id=(format!("{id}-hint")) { (hint) } }
            @if let Some(error) = error { p.field-error id=(format!("{id}-error")) role="alert" { (error) } }
        }
    }
}

/// Renders the field.
#[must_use]
pub fn form_field(props: &FormFieldProps) -> Markup {
    let id = props.input.dom_id();
    let mut described = Vec::new();
    if props.hint.is_some() {
        described.push(format!("{id}-hint"));
    }
    if props.error.is_some() {
        described.push(format!("{id}-error"));
    }
    let control = InputProps {
        invalid: props.error.is_some(),
        described_by: (!described.is_empty()).then(|| described.join(" ")),
        ..props.input.clone()
    };
    field_with(
        &props.label,
        &id,
        props.input.required,
        props.hint.as_deref(),
        props.error.as_deref(),
        input(&control),
    )
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<FormFieldProps> {
    Component::new("form_field", form_field)
        .group("Forms")
        .notes(
            "Every input has a visible label. The hint and the error are tied to the input with \
             `aria-describedby`. Validation happens in the command's `decide`; a rejection comes \
             back through Datastar into the form's error slot.",
        )
        .example(
            "plain",
            FormFieldProps::new("Full name", "name")
                .autocomplete("name")
                .value("Maya Chen"),
        )
        .example(
            "hint",
            FormFieldProps::new("Email", "email")
                .kind(InputKind::Email)
                .required()
                .hint("We send the receipt here."),
        )
        .example(
            "error",
            FormFieldProps {
                error: Some("Enter a Canadian postal code, like V5K 0A1.".into()),
                ..FormFieldProps::new("Postal code", "postal_code")
                    .value("V5K")
                    .required()
            },
        )
        .example(
            "required",
            FormFieldProps::new("Card number", "card_number")
                .required()
                .autocomplete("cc-number")
                .hint("Use 4242 4242 4242 4242, or 4000 0000 0000 0002 to see a decline."),
        )
}
