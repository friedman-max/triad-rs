//! `cargo triad add aggregate <Name>`: write a new aggregate module that passes the gate, and
//! register it in the project's `App`.

use std::fs;
use std::path::{Path, PathBuf};

use crate::project;

/// Usage text for `cargo triad add --help`.
pub const ADD_HELP: &str = "\
cargo triad add: generate model code in the current project

USAGE
  cargo triad add aggregate <Name> [--state-stored]

Writes src/<name>.rs: an aggregate with one command, one event, two errors and a scenario for
each outcome, using the DomainError and Variants derives. Then adds `pub mod <name>;` and
`.aggregate::<<name>::<Name>>(Persistence::EventSourced)` to src/lib.rs, or prints those two
lines when it cannot tell where they go. Existing files are never overwritten.

NAME is UpperCamelCase (`Invoice`, `LineItem`). The module and the error-code prefix are its
snake_case form (`line_item`, `line_item.already_exists`).

  --state-stored    register it as StateStored (one state row) instead of EventSourced
";

const TEMPLATE: &str = include_str!("../templates/add/aggregate.rs.tmpl");

/// `cargo triad add ...`.
///
/// # Errors
/// Usage errors, a missing project, a name that is taken, filesystem errors.
pub fn run(
    args: &[String],
    package: Option<&str>,
    manifest_path: Option<&Path>,
) -> Result<u8, String> {
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{ADD_HELP}");
        return Ok(if args.is_empty() { 2 } else { 0 });
    }
    let mut name: Option<&str> = None;
    let mut state_stored = false;
    let (kind, rest) = args.split_first().ok_or("missing what to add")?;
    if kind != "aggregate" {
        return Err(format!(
            "`cargo triad add {kind}` is not supported; try `cargo triad add aggregate <Name>`"
        ));
    }
    for arg in rest {
        match arg.as_str() {
            "--state-stored" => state_stored = true,
            flag if flag.starts_with('-') => return Err(format!("unknown option `{flag}`")),
            other if name.is_none() => name = Some(other),
            other => return Err(format!("unexpected argument `{other}`")),
        }
    }
    let name = name.ok_or("usage: cargo triad add aggregate <Name>")?;
    validate_aggregate_name(name)?;
    let module = snake_case(name);
    let target = project::locate(package, manifest_path)?;
    let file = add_aggregate(&target.dir, name, &module, state_stored)?;
    println!(
        "Created {} with `{name}`: 1 command, 1 event, 2 errors, 3 scenarios.",
        file.display()
    );
    println!(
        "\nNext:\n  cargo triad check --strict\n  then rename `Create` and add your own commands"
    );
    Ok(0)
}

/// Writes `src/<module>.rs` under `dir` and registers it in `src/lib.rs` when possible. Returns
/// the path written, relative to `dir`.
///
/// # Errors
/// The module exists already, or a filesystem error.
pub fn add_aggregate(
    dir: &Path,
    name: &str,
    module: &str,
    state_stored: bool,
) -> Result<PathBuf, String> {
    let relative = PathBuf::from("src").join(format!("{module}.rs"));
    let path = dir.join(&relative);
    if path.exists() {
        return Err(format!(
            "{} already exists; pick another name or remove it",
            path.display()
        ));
    }
    let lib_path = dir.join("src/lib.rs");
    let lib = fs::read_to_string(&lib_path)
        .map_err(|e| format!("{}: {e} (run this in a triad project)", lib_path.display()))?;
    if lib.contains(&format!("mod {module};")) {
        return Err(format!(
            "src/lib.rs already declares `mod {module};`; pick another name"
        ));
    }
    let source = TEMPLATE.replace("{{Agg}}", name).replace("{{agg}}", module);
    fs::write(&path, source).map_err(|e| format!("{}: {e}", path.display()))?;

    let persistence = if state_stored {
        "StateStored"
    } else {
        "EventSourced"
    };
    let register = format!(".aggregate::<{module}::{name}>(Persistence::{persistence})");
    match register_in_lib(&lib, module, &register) {
        Some(updated) => {
            fs::write(&lib_path, updated).map_err(|e| format!("{}: {e}", lib_path.display()))?;
            println!("Registered `{name}` in src/lib.rs ({persistence}).");
        }
        None => println!(
            "Could not find where to register it. Add these to src/lib.rs yourself:\n  \
             pub mod {module};\n  App::new(..){register}"
        ),
    }
    Ok(relative)
}

/// `lib` with `pub mod <module>;` and the registration added, or `None` when the `App` chain
/// is not in a recognizable shape (no `.aggregate::<` call ending a line).
#[must_use]
pub fn register_in_lib(lib: &str, module: &str, register: &str) -> Option<String> {
    let mut lines: Vec<String> = lib.lines().map(str::to_owned).collect();

    // The registration goes after the last `.aggregate::<...>(...)` call, at its indentation.
    let start = lines.iter().rposition(|l| l.contains(".aggregate::<"))?;
    let mut depth = 0i32;
    let mut end = None;
    for (index, line) in lines.iter().enumerate().skip(start) {
        let from = if index == start {
            line.find(".aggregate::<").unwrap_or(0)
        } else {
            0
        };
        for c in line[from..].chars() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
        }
        if depth <= 0 && line.contains(')') {
            end = Some(index);
            break;
        }
    }
    let end = end?;
    let indent: String = lines[start]
        .chars()
        .take_while(|c| c.is_whitespace())
        .collect();
    let closing = lines[end].trim_end().to_owned();
    let (call_end, terminator) = if let Some(stripped) = closing.strip_suffix(");") {
        (format!("{stripped})"), ";")
    } else if closing.ends_with(')') {
        (closing.clone(), "")
    } else {
        return None;
    };
    lines[end] = call_end;
    let chained = lines[start].trim_start().starts_with('.');
    let new_line = if chained {
        format!("{indent}{register}{terminator}")
    } else {
        // `App::new("x").aggregate::<A>(..)` on one line: continue the chain on the next.
        format!("{indent}    {register}{terminator}")
    };
    lines.insert(end + 1, new_line);

    // `pub mod` after the last top-level `mod`, else after the last top-level `use`, else after
    // the crate docs.
    let top_level = |l: &String| !l.starts_with(' ') && !l.starts_with('\t');
    let module_line = format!("pub mod {module};");
    let position = lines
        .iter()
        .rposition(|l| top_level(l) && (l.starts_with("mod ") || l.starts_with("pub mod ")))
        .or_else(|| {
            lines
                .iter()
                .rposition(|l| top_level(l) && l.starts_with("use ") && l.ends_with(';'))
        });
    match position {
        Some(index) => lines.insert(index + 1, module_line),
        None => {
            let docs = lines.iter().take_while(|l| l.starts_with("//!")).count();
            lines.insert(docs, String::new());
            lines.insert(docs + 1, module_line);
        }
    }
    let mut out = lines.join("\n");
    if lib.ends_with('\n') {
        out.push('\n');
    }
    Some(out)
}

/// Validates an aggregate name: ASCII UpperCamelCase, 1 to 64 characters.
///
/// # Errors
/// A message saying what is wrong with it.
pub fn validate_aggregate_name(name: &str) -> Result<(), String> {
    let mut chars = name.chars();
    let first_upper = chars.next().is_some_and(|c| c.is_ascii_uppercase());
    if !first_upper || !name.chars().all(|c| c.is_ascii_alphanumeric()) || name.len() > 64 {
        return Err(format!(
            "`{name}` is not an UpperCamelCase type name (ASCII letters and digits, starting \
             with a capital letter, at most 64 characters), for example `Invoice` or `LineItem`"
        ));
    }
    if ["Self", "App", "Ctx", "Persistence", "Result", "Option"].contains(&name) {
        return Err(format!("`{name}` would clash with a name the prelude uses"));
    }
    Ok(())
}

/// `LineItem` → `line_item`, `HTTPRoute` → `http_route`.
#[must_use]
pub fn snake_case(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if c.is_ascii_uppercase() {
            let prev_lower =
                i > 0 && (chars[i - 1].is_ascii_lowercase() || chars[i - 1].is_ascii_digit());
            let next_lower = chars.get(i + 1).is_some_and(char::is_ascii_lowercase);
            let prev_upper = i > 0 && chars[i - 1].is_ascii_uppercase();
            if i > 0 && (prev_lower || (prev_upper && next_lower)) {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{register_in_lib, snake_case, validate_aggregate_name};

    #[test]
    fn names() {
        assert_eq!(snake_case("Invoice"), "invoice");
        assert_eq!(snake_case("LineItem"), "line_item");
        assert_eq!(snake_case("HTTPRoute"), "http_route");
        assert_eq!(snake_case("Order2Go"), "order2_go");
        assert!(validate_aggregate_name("LineItem").is_ok());
        for bad in ["lineItem", "Line_Item", "", "App", "Ünicode"] {
            assert!(validate_aggregate_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn registers_after_the_last_aggregate_of_a_chain() {
        let lib = "//! Docs.\n\nuse triad_core::prelude::*;\n\npub fn app() -> App {\n    App::new(\"x\")\n        .runner(\"cargo triad\")\n        .aggregate::<Task>(Persistence::StateStored)\n}\n";
        let out = register_in_lib(
            lib,
            "invoice",
            ".aggregate::<invoice::Invoice>(Persistence::EventSourced)",
        )
        .unwrap();
        assert_eq!(
            out,
            "//! Docs.\n\nuse triad_core::prelude::*;\npub mod invoice;\n\npub fn app() -> App {\n    App::new(\"x\")\n        .runner(\"cargo triad\")\n        .aggregate::<Task>(Persistence::StateStored)\n        .aggregate::<invoice::Invoice>(Persistence::EventSourced)\n}\n"
        );
    }

    #[test]
    fn handles_multi_line_calls_semicolons_and_existing_modules() {
        let lib = "mod a;\n\nfn app() -> App {\n    let app = App::new(\"x\")\n        .aggregate::<a::A>(\n            Persistence::EventSourced,\n        );\n    app\n}\n";
        let out =
            register_in_lib(lib, "b", ".aggregate::<b::B>(Persistence::EventSourced)").unwrap();
        assert!(out.starts_with("mod a;\npub mod b;\n"), "{out}");
        assert!(
            out.contains(
                "        )\n        .aggregate::<b::B>(Persistence::EventSourced);\n    app"
            ),
            "{out}"
        );
        assert!(register_in_lib("fn main() {}\n", "b", ".aggregate::<b::B>(P)").is_none());
    }
}
