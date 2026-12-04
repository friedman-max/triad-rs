//! Datastar's server-sent events, written here instead of depending on the `datastar` crate.
//!
//! We send two event types. The format follows the Datastar JS bundle pinned in
//! [`assets`](crate::assets) (`event: datastar-…`, then `data: <key> <value>` lines, one per line
//! of the value). When that file is upgraded, the tests in this module are re-checked against it.

use std::fmt::Write as _;

/// Where patched elements go. `Outer` (the default) morphs the element with the same `id`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Morph the element with the same id (the default; no selector needed).
    #[default]
    Outer,
    /// Replace the inner HTML of the selected element.
    Inner,
    /// Replace the element with the same id without morphing.
    Replace,
    /// Insert at the start of the selected element.
    Prepend,
    /// Insert at the end of the selected element.
    Append,
    /// Insert before the selected element.
    Before,
    /// Insert after the selected element.
    After,
    /// Remove the selected element.
    Remove,
}

impl Mode {
    fn as_str(self) -> &'static str {
        match self {
            Self::Outer => "outer",
            Self::Inner => "inner",
            Self::Replace => "replace",
            Self::Prepend => "prepend",
            Self::Append => "append",
            Self::Before => "before",
            Self::After => "after",
            Self::Remove => "remove",
        }
    }
}

/// A comment line that keeps idle connections open through proxies and load balancers.
pub const KEEP_ALIVE: &str = ": keep-alive\n\n";

/// A `datastar-patch-elements` event that morphs elements by their `id`.
///
/// ```
/// let event = triad_web::sse::patch_elements("<p id=\"n\">1</p>");
/// assert_eq!(event, "event: datastar-patch-elements\ndata: elements <p id=\"n\">1</p>\n\n");
/// ```
#[must_use]
pub fn patch_elements(elements: &str) -> String {
    PatchElements::new(elements).to_event()
}

/// A `datastar-patch-elements` event with an optional selector and mode.
#[derive(Clone, Debug)]
pub struct PatchElements<'a> {
    elements: &'a str,
    selector: Option<&'a str>,
    mode: Mode,
}

impl<'a> PatchElements<'a> {
    /// Elements to morph by id.
    #[must_use]
    pub fn new(elements: &'a str) -> Self {
        Self {
            elements,
            selector: None,
            mode: Mode::Outer,
        }
    }

    /// A CSS selector for the target (needed by every mode except `Outer` and `Replace`).
    #[must_use]
    pub fn selector(mut self, selector: &'a str) -> Self {
        self.selector = Some(selector);
        self
    }

    /// How the elements are applied.
    #[must_use]
    pub fn mode(mut self, mode: Mode) -> Self {
        self.mode = mode;
        self
    }

    /// The event as it goes on the wire, ending with the blank line that terminates it.
    #[must_use]
    pub fn to_event(&self) -> String {
        let mut out = String::with_capacity(self.elements.len() + 64);
        out.push_str("event: datastar-patch-elements\n");
        if let Some(selector) = self.selector {
            let _ = writeln!(out, "data: selector {}", one_line(selector));
        }
        if self.mode != Mode::Outer {
            let _ = writeln!(out, "data: mode {}", self.mode.as_str());
        }
        data_lines(&mut out, "elements", self.elements);
        out.push('\n');
        out
    }
}

/// A `datastar-patch-signals` event. `json` is a JSON object merged into the page's signals.
///
/// Signals are for UI state only (open panels, previews); domain data travels as HTML.
#[must_use]
pub fn patch_signals(json: &str) -> String {
    let mut out = String::with_capacity(json.len() + 48);
    out.push_str("event: datastar-patch-signals\n");
    data_lines(&mut out, "signals", json);
    out.push('\n');
    out
}

fn data_lines(out: &mut String, key: &str, value: &str) {
    for line in value.lines() {
        let _ = writeln!(out, "data: {key} {line}");
    }
    if value.is_empty() {
        let _ = writeln!(out, "data: {key} ");
    }
}

fn one_line(value: &str) -> String {
    value.replace(['\r', '\n'], " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_line_elements_become_one_data_line_each() {
        let event = patch_elements("<div id=\"a\">\n  <p>x</p>\n</div>");
        assert_eq!(
            event,
            "event: datastar-patch-elements\n\
             data: elements <div id=\"a\">\n\
             data: elements   <p>x</p>\n\
             data: elements </div>\n\n"
        );
    }

    #[test]
    fn selector_and_mode_come_before_elements() {
        let event = PatchElements::new("<li>new</li>")
            .selector("#list")
            .mode(Mode::Append)
            .to_event();
        assert_eq!(
            event,
            "event: datastar-patch-elements\n\
             data: selector #list\n\
             data: mode append\n\
             data: elements <li>new</li>\n\n"
        );
    }

    #[test]
    fn signals_are_one_json_object() {
        assert_eq!(
            patch_signals("{\"open\":true}"),
            "event: datastar-patch-signals\ndata: signals {\"open\":true}\n\n"
        );
    }

    #[test]
    fn a_selector_cannot_break_the_frame() {
        let event = PatchElements::new("<p></p>")
            .selector("#a\ndata: mode remove")
            .mode(Mode::Inner)
            .to_event();
        assert!(event.contains("data: selector #a data: mode remove\n"));
    }
}
