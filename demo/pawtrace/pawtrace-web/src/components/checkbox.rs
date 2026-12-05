//! `checkbox`: on or off.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::{Component, Layout};
use triad_web::maud::{Markup, html};

/// A labelled checkbox.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CheckboxProps {
    /// Command field name. A boolean field is `true` when checked.
    pub name: String,
    /// Label, clickable.
    pub label: String,
    /// Checked.
    pub checked: bool,
    /// Cannot change now.
    pub disabled: bool,
    /// A second line under the label.
    pub hint: Option<String>,
}

/// Renders the checkbox inside its label.
#[must_use]
pub fn checkbox(props: &CheckboxProps) -> Markup {
    html! {
        label.checkbox {
            input type="checkbox" name=(props.name) value="true" checked[props.checked] disabled[props.disabled];
            span.checkbox-text {
                span { (props.label) }
                @if let Some(hint) = &props.hint { span.choice-hint { (hint) } }
            }
        }
    }
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<CheckboxProps> {
    Component::new("checkbox", checkbox)
        .group("Forms")
        .layout(Layout::Centered)
        .notes("The label wraps the input, so the whole line is clickable.")
        .example(
            "off",
            CheckboxProps {
                name: "gift".into(),
                label: "This is a gift".into(),
                ..CheckboxProps::default()
            },
        )
        .example(
            "on",
            CheckboxProps {
                name: "save".into(),
                label: "Save my details".into(),
                checked: true,
                hint: Some("Next time, checkout is one step.".into()),
                ..CheckboxProps::default()
            },
        )
        .example(
            "disabled",
            CheckboxProps {
                name: "subscribe".into(),
                label: "Subscribe and save 5%".into(),
                disabled: true,
                ..CheckboxProps::default()
            },
        )
}
