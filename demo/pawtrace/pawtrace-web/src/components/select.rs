//! `select`: pick one of a few. A native select, segmented pills, or radio cards.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::Component;
use triad_web::maud::{Markup, html};

/// How the choices are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum SelectKind {
    /// A native `<select>`: many choices, little room.
    #[default]
    Native,
    /// Radio buttons drawn as pills (sizes, periods).
    Segmented,
    /// Radio buttons drawn as cards with a hint (delivery options).
    Cards,
}

/// One choice.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Choice {
    /// Submitted value.
    pub value: String,
    /// Visible text.
    pub label: String,
    /// Extra line on a card (price, arrival).
    pub hint: Option<String>,
    /// Shown but not selectable.
    pub disabled: bool,
}

impl Choice {
    /// A choice whose value and label are given.
    #[must_use]
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            hint: None,
            disabled: false,
        }
    }

    /// The same choice with a hint line.
    #[must_use]
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

/// A single-choice control.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SelectProps {
    /// Command field name.
    pub name: String,
    /// The visible label (a `<label>` or a `<legend>`).
    pub label: String,
    /// Choices.
    pub choices: Vec<Choice>,
    /// The selected value.
    pub selected: Option<String>,
    /// Look.
    pub kind: SelectKind,
    /// Hide the label visually (it stays for screen readers).
    pub label_hidden: bool,
    /// A Datastar signal to bind the value to (`period`), for controls that re-query.
    pub bind: Option<String>,
}

/// Renders the control.
#[must_use]
pub fn select(props: &SelectProps) -> Markup {
    let selected = |c: &Choice| props.selected.as_deref() == Some(c.value.as_str());
    let label_class = if props.label_hidden {
        "sr-only"
    } else {
        "field-label"
    };
    match props.kind {
        SelectKind::Native => html! {
            label.select-wrap {
                span class=(label_class) { (props.label) }
                select.input.select name=(props.name) data-bind=[props.bind.as_deref()] {
                    @for choice in &props.choices {
                        option value=(choice.value) selected[selected(choice)] disabled[choice.disabled] { (choice.label) }
                    }
                }
            }
        },
        SelectKind::Segmented | SelectKind::Cards => {
            let class = if props.kind == SelectKind::Segmented {
                "segmented"
            } else {
                "radio-cards"
            };
            html! {
                fieldset class=(class) {
                    legend class=(label_class) { (props.label) }
                    div.choices {
                        @for choice in &props.choices {
                            label.choice {
                                input type="radio" name=(props.name) value=(choice.value)
                                    checked[selected(choice)] disabled[choice.disabled]
                                    data-bind=[props.bind.as_deref()];
                                span.choice-body {
                                    span.choice-label { (choice.label) }
                                    @if let Some(hint) = &choice.hint { span.choice-hint { (hint) } }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn delivery() -> Vec<Choice> {
    vec![
        Choice::new("Standard", "Standard").hint("Free · arrives Mon, Dec 7"),
        Choice::new("Express", "Express").hint("$12.00 · arrives tomorrow"),
        Choice::new("Pickup", "Pick up at YVR-1").hint("Free · ready in 2 hours"),
    ]
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<SelectProps> {
    Component::new("select", select)
        .group("Forms")
        .notes("Native for long lists. Segmented and cards are real radio buttons in a fieldset with a legend, so arrow keys move between choices.")
        .example("native", SelectProps {
            name: "period".into(), label: "Period".into(), kind: SelectKind::Native, selected: Some("mtd".into()),
            choices: vec![Choice::new("mtd", "Month to date"), Choice::new("7d", "Last 7 days"), Choice::new("qtd", "Quarter to date")],
            ..SelectProps::default()
        })
        .example("segmented", SelectProps {
            name: "size".into(), label: "Bag size".into(), kind: SelectKind::Segmented, selected: Some("12kg".into()),
            choices: vec![Choice::new("3kg", "3 kg"), Choice::new("6kg", "6 kg"), Choice::new("12kg", "12 kg"), Choice { disabled: true, ..Choice::new("20kg", "20 kg") }],
            ..SelectProps::default()
        })
        .example("cards", SelectProps {
            name: "delivery".into(), label: "Delivery".into(), kind: SelectKind::Cards, selected: Some("Standard".into()),
            choices: delivery(), ..SelectProps::default()
        })
}
