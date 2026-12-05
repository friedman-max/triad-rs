//! Rust source for teaching pages: a small highlighter and snippet extraction.
//!
//! The dev dashboard uses these to show the code behind a scenario, and a web app can use them
//! to put real, current code on its own pages. The highlighter is a tokenizer, not a parser:
//! it knows keywords, strings, comments, numbers, lifetimes, attributes, macros, and that a
//! capitalised name is a type or a variant. That is enough to make a snippet readable.
//!
//! [`highlight_rust`] returns HTML: the source, escaped, with `<span class="hl-…">` around
//! tokens. Style the classes however you like; the dashboard's colors are in its own CSS.
//!
//! | Class | Token |
//! |---|---|
//! | `hl-k` | keyword (`fn`, `let`, `match`, `self`, …) |
//! | `hl-s` | string or char literal |
//! | `hl-c` | comment, doc comments included |
//! | `hl-n` | number |
//! | `hl-t` | type or enum variant (a capitalised name) |
//! | `hl-f` | function name, at its definition or a call |
//! | `hl-m` | macro (`vec!`, `format!`) |
//! | `hl-a` | attribute (`#[derive(…)]`) |
//! | `hl-l` | lifetime (`'static`) |

use std::fmt::Write as _;

/// Rust keywords, strict and reserved, plus the primitive types.
const KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while", "bool", "char", "str", "u8", "u16", "u32", "u64", "u128",
    "usize", "i8", "i16", "i32", "i64", "i128", "isize", "f32", "f64",
];

/// Escapes `&`, `<`, `>` and `"` for HTML text and attribute values.
#[must_use]
pub fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    push_escaped(&mut out, text);
    out
}

fn push_escaped(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
}

fn push_span(out: &mut String, class: &str, text: &str) {
    let _ = write!(out, "<span class=\"{class}\">");
    push_escaped(out, text);
    out.push_str("</span>");
}

/// The end (exclusive, a char index) of a string literal whose opening quote is at `open`.
fn string_end(chars: &[char], open: usize) -> usize {
    let mut i = open + 1;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 2,
            '"' => return i + 1,
            _ => i += 1,
        }
    }
    chars.len()
}

/// The end of a raw string `r#"…"#` starting at `start` (the `r`), if it is one.
fn raw_string_end(chars: &[char], start: usize) -> Option<usize> {
    let mut i = start + 1;
    let mut hashes = 0;
    while chars.get(i) == Some(&'#') {
        hashes += 1;
        i += 1;
    }
    if chars.get(i) != Some(&'"') {
        return None;
    }
    i += 1;
    while i < chars.len() {
        if chars[i] == '"' && (1..=hashes).all(|n| chars.get(i + n) == Some(&'#')) {
            return Some(i + 1 + hashes);
        }
        i += 1;
    }
    Some(chars.len())
}

/// The end of a block comment opened at `open`; block comments nest in Rust.
fn block_comment_end(chars: &[char], open: usize) -> usize {
    let mut depth = 0;
    let mut i = open;
    while i < chars.len() {
        if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
            depth += 1;
            i += 2;
        } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
            depth -= 1;
            i += 2;
            if depth == 0 {
                return i;
            }
        } else {
            i += 1;
        }
    }
    chars.len()
}

/// The end of a char literal at `open`, or `None` when the quote starts a lifetime.
fn char_end(chars: &[char], open: usize) -> Option<usize> {
    match chars.get(open + 1) {
        Some('\\') => {
            let mut i = open + 2;
            while i < chars.len() && chars[i] != '\'' && chars[i] != '\n' {
                i += 1;
            }
            (chars.get(i) == Some(&'\'')).then_some(i + 1)
        }
        Some(_) if chars.get(open + 2) == Some(&'\'') => Some(open + 3),
        _ => None,
    }
}

fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}

fn is_ident(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

/// Highlights Rust source as HTML. Unknown or unbalanced input is still escaped and returned
/// whole; the highlighter never drops text.
///
/// ```
/// let html = triad_http::code::highlight_rust("let x = \"a<b\"; // done");
/// assert_eq!(
///     html,
///     "<span class=\"hl-k\">let</span> x = <span class=\"hl-s\">&quot;a&lt;b&quot;</span>; \
///      <span class=\"hl-c\">// done</span>"
/// );
/// ```
#[must_use]
pub fn highlight_rust(src: &str) -> String {
    let chars: Vec<char> = src.chars().collect();
    let text = |from: usize, to: usize| chars[from..to].iter().collect::<String>();
    let mut out = String::with_capacity(src.len() * 2);
    let mut previous_word = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if c == '/' && next == Some('/') {
            let end = chars[i..]
                .iter()
                .position(|&c| c == '\n')
                .map_or(chars.len(), |n| i + n);
            push_span(&mut out, "hl-c", &text(i, end));
            i = end;
        } else if c == '/' && next == Some('*') {
            let end = block_comment_end(&chars, i);
            push_span(&mut out, "hl-c", &text(i, end));
            i = end;
        } else if c == '"' {
            let end = string_end(&chars, i);
            push_span(&mut out, "hl-s", &text(i, end));
            i = end;
        } else if (c == 'r' || (c == 'b' && next == Some('r')))
            && raw_string_end(&chars, i + usize::from(c == 'b')).is_some()
        {
            let end = raw_string_end(&chars, i + usize::from(c == 'b')).unwrap_or(chars.len());
            push_span(&mut out, "hl-s", &text(i, end));
            i = end;
        } else if c == 'b' && (next == Some('"') || next == Some('\'')) {
            let end = if next == Some('"') {
                string_end(&chars, i + 1)
            } else {
                char_end(&chars, i + 1).unwrap_or(i + 2)
            };
            push_span(&mut out, "hl-s", &text(i, end));
            i = end;
        } else if c == '\'' {
            if let Some(end) = char_end(&chars, i) {
                push_span(&mut out, "hl-s", &text(i, end));
                i = end;
            } else if next.is_some_and(is_ident_start) {
                let mut end = i + 1;
                while end < chars.len() && is_ident(chars[end]) {
                    end += 1;
                }
                push_span(&mut out, "hl-l", &text(i, end));
                i = end;
            } else {
                push_escaped(&mut out, "'");
                i += 1;
            }
        } else if c == '#'
            && (next == Some('[') || (next == Some('!') && chars.get(i + 2) == Some(&'[')))
        {
            let mut depth = 0;
            let mut end = i;
            while end < chars.len() {
                match chars[end] {
                    '[' => depth += 1,
                    ']' => {
                        depth -= 1;
                        if depth == 0 {
                            end += 1;
                            break;
                        }
                    }
                    '"' => {
                        end = string_end(&chars, end);
                        continue;
                    }
                    _ => {}
                }
                end += 1;
            }
            push_span(&mut out, "hl-a", &text(i, end.min(chars.len())));
            i = end.min(chars.len());
        } else if c.is_ascii_digit() {
            let mut end = i + 1;
            while end < chars.len()
                && (is_ident(chars[end])
                    || (chars[end] == '.' && chars.get(end + 1).is_some_and(char::is_ascii_digit)))
            {
                end += 1;
            }
            push_span(&mut out, "hl-n", &text(i, end));
            i = end;
        } else if is_ident_start(c) {
            let mut end = i + 1;
            while end < chars.len() && is_ident(chars[end]) {
                end += 1;
            }
            let word = text(i, end);
            let after = chars.get(end).copied();
            let class = if after == Some('!') && chars.get(end + 1) != Some(&'=') {
                Some("hl-m")
            } else if KEYWORDS.contains(&word.as_str()) {
                Some("hl-k")
            } else if previous_word == "fn"
                || after == Some('(')
                || after == Some(':')
                    && chars.get(end + 1) == Some(&':')
                    && chars.get(end + 2) == Some(&'<')
            {
                Some("hl-f")
            } else if word.starts_with(|c: char| c.is_uppercase()) {
                Some("hl-t")
            } else {
                None
            };
            if class == Some("hl-m") {
                push_span(&mut out, "hl-m", &format!("{word}!"));
                end += 1;
            } else if let Some(class) = class {
                push_span(&mut out, class, &word);
            } else {
                push_escaped(&mut out, &word);
            }
            previous_word = word;
            i = end;
            continue;
        } else {
            push_escaped(&mut out, &c.to_string());
            i += 1;
        }
        if !c.is_whitespace() {
            previous_word.clear();
        }
    }
    out
}

/// A piece of a source file: its lines `start..=end` (1-based), dedented.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snippet {
    /// First line, counted from 1.
    pub start: usize,
    /// Last line, counted from 1.
    pub end: usize,
    /// The lines, with their common indent removed.
    pub code: String,
}

/// The most lines [`snippet_at`] returns.
pub const MAX_SNIPPET_LINES: usize = 60;

/// Bracket depth change of one line, ignoring brackets inside strings and comments. `state`
/// carries an open block comment or string from line to line.
fn bracket_delta(line: &str, state: &mut Scan) -> i32 {
    let chars: Vec<char> = line.chars().collect();
    let mut delta = 0;
    let mut i = 0;
    while i < chars.len() {
        match state {
            Scan::Comment(depth) => {
                if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    *depth -= 1;
                    if *depth == 0 {
                        *state = Scan::Code;
                    }
                    i += 2;
                } else if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                    *depth += 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            Scan::Str => {
                match chars[i] {
                    '\\' => i += 1,
                    '"' => *state = Scan::Code,
                    _ => {}
                }
                i += 1;
            }
            Scan::Code => {
                match chars[i] {
                    '/' if chars.get(i + 1) == Some(&'/') => break,
                    '/' if chars.get(i + 1) == Some(&'*') => {
                        *state = Scan::Comment(1);
                        i += 1;
                    }
                    '"' => *state = Scan::Str,
                    '\'' => {
                        if let Some(end) = char_end(&chars, i) {
                            i = end;
                            continue;
                        }
                    }
                    '(' | '[' | '{' => delta += 1,
                    ')' | ']' | '}' => delta -= 1,
                    _ => {}
                }
                i += 1;
            }
        }
    }
    delta
}

enum Scan {
    Code,
    Str,
    Comment(u32),
}

/// Removes the indent every non-blank line shares.
#[must_use]
pub fn dedent(lines: &[&str]) -> String {
    let indent = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .map(|line| line.get(indent..).unwrap_or("").trim_end())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The expression around `line` (1-based): a method chain is followed up to its first line
/// and down to its last, and brackets opened on the way are closed. This is what a catalog
/// `file:line` points into: `scenario("…")` and the `.given…`/`.when` line under it give the
/// whole scenario.
///
/// `None` when `line` is past the end of `src`. At most [`MAX_SNIPPET_LINES`] lines.
#[must_use]
pub fn snippet_at(src: &str, line: usize) -> Option<Snippet> {
    let lines: Vec<&str> = src.lines().collect();
    let index = line.checked_sub(1).filter(|&index| index < lines.len())?;
    let mut start = index;
    while start > 0 && lines[start].trim_start().starts_with('.') {
        start -= 1;
    }
    let mut depth = 0;
    let mut state = Scan::Code;
    let mut end = start;
    for (at, text) in lines.iter().enumerate().skip(start) {
        depth += bracket_delta(text, &mut state);
        end = at;
        if at - start + 1 >= MAX_SNIPPET_LINES {
            break;
        }
        let continues = lines
            .get(at + 1)
            .is_some_and(|next| next.trim_start().starts_with('.'));
        if at >= index && depth <= 0 && !continues && matches!(state, Scan::Code) {
            break;
        }
    }
    Some(Snippet {
        start: start + 1,
        end: end + 1,
        code: dedent(&lines[start..=end]),
    })
}

/// The lines between `// region: name` and its `// endregion`, dedented, without the
/// markers. Regions nest; marker lines of inner regions are left out too. `None` if there is
/// no such region. The markers are the ones rust-analyzer folds on.
///
/// ```
/// let src = "fn a() {}\n// region: b\nfn b() {\n    1\n}\n// endregion\n";
/// assert_eq!(triad_http::code::region(src, "b").as_deref(), Some("fn b() {\n    1\n}"));
/// ```
#[must_use]
pub fn region(src: &str, name: &str) -> Option<String> {
    let lines: Vec<&str> = src.lines().collect();
    let open = lines.iter().position(|line| {
        line.trim()
            .strip_prefix("// region:")
            .is_some_and(|rest| rest.trim() == name)
    })?;
    let mut depth = 0;
    let mut body = Vec::new();
    for line in &lines[open + 1..] {
        let trimmed = line.trim();
        if trimmed.starts_with("// region:") {
            depth += 1;
            continue;
        }
        if trimmed.starts_with("// endregion") {
            if depth == 0 {
                return Some(dedent(&body));
            }
            depth -= 1;
            continue;
        }
        body.push(line);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keywords_types_calls_and_macros() {
        assert_eq!(
            highlight_rust("pub fn place(cart: &Cart) -> Vec<Event> { vec![] }"),
            "<span class=\"hl-k\">pub</span> <span class=\"hl-k\">fn</span> \
             <span class=\"hl-f\">place</span>(cart: &amp;<span class=\"hl-t\">Cart</span>) -&gt; \
             <span class=\"hl-t\">Vec</span>&lt;<span class=\"hl-t\">Event</span>&gt; { \
             <span class=\"hl-m\">vec!</span>[] }"
        );
    }

    #[test]
    fn strings_keep_escapes_and_comments_run_to_the_end_of_the_line() {
        let html = highlight_rust("let s = \"a \\\" // b\"; // c\nlet t = 1;");
        assert!(html.contains("<span class=\"hl-s\">&quot;a \\&quot; // b&quot;</span>"));
        assert!(html.contains("<span class=\"hl-c\">// c</span>\n"));
        assert!(html.ends_with("<span class=\"hl-n\">1</span>;"));
    }

    #[test]
    fn lifetimes_chars_attributes_raw_strings_and_numbers() {
        let html =
            highlight_rust("#[derive(Debug)]\nfn f<'a>(c: char) { 'x'; r#\"q\"#; 1_000.5; }");
        assert!(html.starts_with("<span class=\"hl-a\">#[derive(Debug)]</span>"));
        assert!(html.contains("<span class=\"hl-l\">'a</span>"));
        assert!(html.contains("<span class=\"hl-s\">'x'</span>"));
        assert!(html.contains("<span class=\"hl-s\">r#&quot;q&quot;#</span>"));
        assert!(html.contains("<span class=\"hl-n\">1_000.5</span>"));
        assert!(html.contains("<span class=\"hl-k\">char</span>"));
    }

    #[test]
    fn turbofish_calls_and_not_equal_are_not_macros() {
        let html = highlight_rust("x.given::<Cart>(a != b)");
        assert!(html.contains("<span class=\"hl-f\">given</span>::&lt;"));
        assert!(html.contains("a != b"));
    }

    #[test]
    fn unterminated_input_is_kept_whole() {
        for src in ["\"open", "/* open", "r#\"open", "#[open", "'"] {
            let html = highlight_rust(src);
            let text = html
                .replace("<span class=\"hl-s\">", "")
                .replace("<span class=\"hl-c\">", "")
                .replace("<span class=\"hl-a\">", "")
                .replace("</span>", "")
                .replace("&quot;", "\"");
            assert_eq!(text, src);
        }
    }

    const BLOCK: &str = r#"fn behaviors() {
    vec![
        scenario("List a product")
            .when(input.clone())
            .then("command emits Listed")
            .and("state has listed true"),
        scenario("Relist")
            .given_events([Listed {
                name: "a".into(),
            }
            .into()])
            .when(other)
            .then("command rejects"),
    ]
}"#;

    #[test]
    fn a_scenario_line_gives_the_whole_chain() {
        let snippet = snippet_at(BLOCK, 4).expect("in range");
        assert_eq!((snippet.start, snippet.end), (3, 6));
        assert_eq!(
            snippet.code,
            "scenario(\"List a product\")\n    .when(input.clone())\n    \
             .then(\"command emits Listed\")\n    .and(\"state has listed true\"),"
        );
        let snippet = snippet_at(BLOCK, 8).expect("in range");
        assert_eq!((snippet.start, snippet.end), (7, 13));
        assert!(snippet.code.ends_with(".then(\"command rejects\"),"));
    }

    #[test]
    fn a_plain_line_gives_its_statement_and_out_of_range_is_none() {
        let src = "let a = 1;\nlet b = f(\n    2,\n);\nlet c = 3;";
        assert_eq!(snippet_at(src, 2).map(|s| (s.start, s.end)), Some((2, 4)));
        assert_eq!(
            snippet_at(src, 1).map(|s| s.code),
            Some("let a = 1;".into())
        );
        assert_eq!(snippet_at(src, 0), None);
        assert_eq!(snippet_at(src, 9), None);
    }

    #[test]
    fn brackets_in_strings_and_comments_do_not_count() {
        let src = "call(\"(\", ')' /* ( */) // (\nnext();";
        assert_eq!(snippet_at(src, 1).map(|s| s.end), Some(1));
    }

    #[test]
    fn long_expressions_are_cut() {
        let src = format!("f(\n{})", "    1,\n".repeat(100));
        let snippet = snippet_at(&src, 1).expect("in range");
        assert_eq!(snippet.end - snippet.start + 1, MAX_SNIPPET_LINES);
    }

    #[test]
    fn regions_nest_and_missing_regions_are_none() {
        let src = "// region: outer\n    a();\n    // region: inner\n    b();\n    // endregion\n    c();\n// endregion\n";
        assert_eq!(region(src, "outer").as_deref(), Some("a();\nb();\nc();"));
        assert_eq!(region(src, "inner").as_deref(), Some("b();"));
        assert_eq!(region(src, "nope"), None);
        assert_eq!(region("// region: open\nx();", "open"), None);
    }
}
