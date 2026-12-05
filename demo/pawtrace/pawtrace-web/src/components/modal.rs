//! `modal`: a native `<dialog>`. Focus moves in, Escape closes it, focus returns.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::Component;
use triad_web::maud::{Markup, html};

/// A dialog and the button that opens it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ModalProps {
    /// Dialog id (unique on the page).
    pub id: String,
    /// The opening button's label.
    pub trigger: String,
    /// Dialog title.
    pub title: String,
    /// Body text, for the gallery. Pages pass markup to [`modal_with`].
    pub body: String,
    /// Confirm button label; absent for a dialog that holds its own form.
    pub confirm: Option<String>,
    /// Open when the page loads (the gallery shows it open).
    pub open: bool,
}

/// The dialog around `body`, with its trigger. `showModal()` and `close()` are the browser's;
/// Datastar only calls them.
#[must_use]
pub fn modal_with(props: &ModalProps, body: Markup) -> Markup {
    let title_id = format!("{}-title", props.id);
    let el = format!("document.getElementById('{}')", props.id);
    html! {
        button.btn.btn-secondary.btn-md type="button" aria-haspopup="dialog"
            data-on:click=(format!("{el}.showModal()")) { span.btn-label { (props.trigger) } }
        dialog.modal id=(props.id) aria-labelledby=(title_id)
            data-init=[props.open.then(|| format!("{el}.showModal()"))] {
            div.modal-inner {
                h2.modal-title id=(title_id) { (props.title) }
                div.modal-body { (body) }
                div.modal-actions {
                    button.btn.btn-secondary.btn-md type="button" data-on:click=(format!("{el}.close()")) {
                        span.btn-label { "Cancel" }
                    }
                    @if let Some(confirm) = &props.confirm {
                        button.btn.btn-primary.btn-md type="button" data-on:click=(format!("{el}.close()")) {
                            span.btn-label { (confirm) }
                        }
                    }
                }
            }
        }
    }
}

/// Renders the dialog with its body text.
#[must_use]
pub fn modal(props: &ModalProps) -> Markup {
    modal_with(props, html! { p { (props.body) } })
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<ModalProps> {
    Component::new("modal", modal)
        .group("Feedback")
        .notes("A native `<dialog>` opened with `showModal()`: the browser traps focus, closes it on Escape and returns focus to the trigger. A command form can sit in the body; Cancel calls `close()`.")
        .example("confirm", ModalProps { id: "cancel-po".into(), trigger: "Cancel PO".into(), title: "Cancel PO-2306?".into(), body: "The supplier is told by email. This cannot be undone.".into(), confirm: Some("Cancel purchase order".into()), open: false })
        .example("open", ModalProps { id: "receive-po".into(), trigger: "Receive".into(), title: "Receive PO-2307".into(), body: "25 units of Feather Wand Teaser arrive at YVR-1.".into(), confirm: Some("Receive stock".into()), open: true })
}
