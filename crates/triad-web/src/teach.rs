//! Teaching pages: real code and the data-flow diagram, as markup.
//!
//! A page that explains how the app works should show the app's own code, so it cannot drift
//! from what runs. Mark a piece of code with `// region: name` and `// endregion` (the markers
//! rust-analyzer folds on), take it with [`region`] from an `include_str!` of the file, and
//! render it with [`rust`]. A test that every named region exists keeps the page honest when
//! the code moves.
//!
//! ```
//! use triad_web::teach;
//!
//! const SRC: &str = "fn a() {}\n// region: greet\nfn greet() -> &'static str {\n    \"hi\"\n}\n// endregion\n";
//! let code = teach::region(SRC, "greet").expect("the region is marked");
//! let html = teach::rust(&code).into_string();
//! assert!(html.starts_with("<span class=\"hl-k\">fn</span> <span class=\"hl-f\">greet</span>"));
//! ```
//!
//! [`flow`] draws the request → command → decide → log → processes / projections → queries →
//! live pages diagram with some steps highlighted; put [`FLOW_CSS`] in the stylesheet and set
//! the `--flow-*` variables for your colors.

use maud::{Markup, PreEscaped};

pub use triad_http::code::{Snippet, dedent, region, snippet_at};
pub use triad_http::flow::{CSS as FLOW_CSS, Stage};

/// Rust source, escaped and highlighted with `<span class="hl-…">` (see
/// [`triad_http::code`] for the classes). Wrap it in `pre` and `code` yourself, so the
/// component decides the frame.
#[must_use]
pub fn rust(src: &str) -> Markup {
    PreEscaped(triad_http::code::highlight_rust(src))
}

/// The data-flow diagram with `on` highlighted, its element ids starting `{id}-` so a page can
/// show it more than once.
#[must_use]
pub fn flow(id: &str, on: &[Stage]) -> Markup {
    PreEscaped(triad_http::flow::svg_with_id(id, on))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_is_escaped_once() {
        assert_eq!(
            rust("a < b").into_string(),
            "a &lt; b",
            "the highlighter escapes; PreEscaped must not escape again"
        );
        let svg = flow("step-2", &[Stage::Log]).into_string();
        assert!(svg.contains("id=\"step-2-t\""));
        assert!(svg.contains("data-stage=\"log\" class=\"flow-stage flow-on\""));
    }
}
