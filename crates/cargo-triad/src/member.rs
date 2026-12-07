//! `cargo triad add command <Aggregate> <Command> --emits <Event>` and
//! `cargo triad add event <Aggregate> <Event>`: add a variant to an existing aggregate.
//!
//! The edits target the layout `cargo triad add aggregate` writes: `pub enum <Agg>Command` and
//! `pub enum <Agg>Event` deriving `Variants`, `match command {` in `decide`, `match event {` in
//! `evolve`, `.command_docs_of::<..>()` in `declaration()` and `vec![` in `scenarios()`. Every
//! edit is planned first. When one anchor is missing nothing is written, and the snippets are
//! printed for you to paste instead.

use std::fs;
use std::path::{Path, PathBuf};

use crate::add::{snake_case, validate_aggregate_name};
use crate::project;

/// What to add.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Member {
    /// A command that emits `emits` (added as a new event when the aggregate lacks it).
    Command {
        /// The command variant, UpperCamelCase.
        name: String,
        /// The event it emits, UpperCamelCase.
        emits: String,
    },
    /// An event, applied in `evolve`.
    Event {
        /// The event variant, UpperCamelCase.
        name: String,
    },
}

/// The outcome of [`plan`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    /// Every anchor was found: the new source.
    Edited(String),
    /// Some anchor was missing: the snippets to paste, and what was missing.
    Manual {
        /// The anchors that were not found.
        missing: Vec<String>,
        /// Where each snippet goes, and the snippet.
        snippets: Vec<(String, String)>,
    },
}

/// `cargo triad add command|event ...`. `kind` is `command` or `event`.
///
/// # Errors
/// Usage errors, a missing project or aggregate, a name that is taken, filesystem errors.
pub fn run(
    kind: &str,
    args: &[String],
    package: Option<&str>,
    manifest_path: Option<&Path>,
) -> Result<u8, String> {
    let usage = if kind == "command" {
        "usage: cargo triad add command <Aggregate> <Command> --emits <Event>"
    } else {
        "usage: cargo triad add event <Aggregate> <Event>"
    };
    let mut names: Vec<&str> = Vec::new();
    let mut emits: Option<&str> = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--emits" if kind == "command" => {
                emits = Some(rest.next().ok_or("--emits needs an event name")?.as_str());
            }
            flag if flag.starts_with('-') => return Err(format!("unknown option `{flag}`")),
            other => names.push(other),
        }
    }
    let [aggregate, name] = names[..] else {
        return Err(usage.to_owned());
    };
    validate_aggregate_name(aggregate)?;
    validate_variant_name(name)?;
    let member = if kind == "command" {
        let emits = emits.ok_or_else(|| format!("{usage} (the event it emits is required)"))?;
        validate_variant_name(emits)?;
        Member::Command {
            name: name.to_owned(),
            emits: emits.to_owned(),
        }
    } else {
        Member::Event {
            name: name.to_owned(),
        }
    };
    let target = project::locate(package, manifest_path)?;
    let (file, plan) = add_member(&target.dir, aggregate, &member)?;
    match plan {
        Plan::Edited(_) => {
            match &member {
                Member::Command { name, emits } => {
                    println!(
                        "Added `{aggregate}.{name}` (emits `{emits}`) to {}: the variant, a \
                         `decide` arm, the declaration and a TODO scenario.",
                        file.display()
                    );
                    println!(
                        "\nNext:\n  fill in the `decide` arm and the scenario, then rename \
                         the scenario\n  cargo triad check --strict"
                    );
                }
                Member::Event { name } => {
                    println!(
                        "Added `{aggregate}.{name}` to {}: the variant and an `evolve` arm.",
                        file.display()
                    );
                    println!(
                        "\nNext:\n  apply it in the `evolve` arm\n  emit it from a command: \
                         cargo triad add command {aggregate} <Command> --emits {name}"
                    );
                }
            }
            Ok(0)
        }
        Plan::Manual { missing, snippets } => {
            println!(
                "{} is not in the `cargo triad add aggregate` layout ({} not found), so \
                 nothing was changed. Add these yourself:",
                file.display(),
                missing.join(", ")
            );
            for (place, snippet) in snippets {
                println!("\n{place}:\n{snippet}");
            }
            Ok(0)
        }
    }
}

/// Plans the edit of the file holding `aggregate` under `dir` and writes it when every anchor
/// was found. Returns the file, relative to `dir`, and the plan.
///
/// # Errors
/// No file declares the aggregate, the name is taken, or a filesystem error.
pub fn add_member(dir: &Path, aggregate: &str, member: &Member) -> Result<(PathBuf, Plan), String> {
    let enum_line = format!("pub enum {aggregate}Command {{");
    let candidates = [
        PathBuf::from("src").join(format!("{}.rs", snake_case(aggregate))),
        PathBuf::from("src/lib.rs"),
    ];
    let (relative, source) = candidates
        .iter()
        .find_map(|relative| {
            let source = fs::read_to_string(dir.join(relative)).ok()?;
            source
                .lines()
                .any(|line| line.trim() == enum_line)
                .then(|| (relative.clone(), source))
        })
        .ok_or_else(|| {
            format!(
                "no `{enum_line} .. }}` in {} or src/lib.rs; add the aggregate first with \
                 `cargo triad add aggregate {aggregate}`",
                candidates[0].display()
            )
        })?;
    let plan = plan(&source, aggregate, member)?;
    if let Plan::Edited(updated) = &plan {
        let path = dir.join(&relative);
        fs::write(&path, updated).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok((relative, plan))
}

/// Validates a command or event name: the same rules as an aggregate name.
///
/// # Errors
/// A message saying what is wrong with it.
pub fn validate_variant_name(name: &str) -> Result<(), String> {
    validate_aggregate_name(name)
}

/// `LineItem` → `LINE_ITEM`, the constant `#[derive(Variants)]` generates.
#[must_use]
pub fn screaming_snake(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push('_');
        }
        out.extend(c.to_uppercase());
    }
    out
}

/// How an existing variant is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// `Name,`: this generator can build it.
    Unit,
    /// `Name { .. }` or `Name(..)`.
    Fields,
}

/// The new source with `member` added, or the snippets when an anchor is missing.
///
/// # Errors
/// The aggregate has no command enum, or the name is taken.
pub fn plan(source: &str, aggregate: &str, member: &Member) -> Result<Plan, String> {
    let command_enum = format!("{aggregate}Command");
    let event_enum = format!("{aggregate}Event");
    let mut lines: Vec<String> = source.lines().map(str::to_owned).collect();
    let commands = enum_body(&lines, &command_enum)
        .ok_or_else(|| format!("no `pub enum {command_enum}` in this file"))?;
    let events = enum_body(&lines, &event_enum);
    let variant = |range: Option<(usize, usize)>, name: &str| {
        range.and_then(|(start, end)| variant_shape(&lines[start..end], name))
    };

    let (event, new_event) = match member {
        Member::Command { name, emits } => {
            if variant(Some(commands), name).is_some() {
                return Err(format!("`{command_enum}::{name}` exists already"));
            }
            match variant(events, emits) {
                Some(Shape::Unit) => (emits.as_str(), false),
                Some(Shape::Fields) => {
                    return Err(format!(
                        "`{event_enum}::{emits}` has fields, so the generator cannot build it; \
                         pass a new event name, or add the command by hand"
                    ));
                }
                None => (emits.as_str(), true),
            }
        }
        Member::Event { name } => {
            if variant(events, name).is_some() {
                return Err(format!("`{event_enum}::{name}` exists already"));
            }
            (name.as_str(), true)
        }
    };

    let mut missing = Vec::new();
    let mut snippets = Vec::new();
    // Each edit is (line index to insert before, lines). Applied bottom-up so indexes hold.
    let mut edits: Vec<(usize, Vec<String>)> = Vec::new();

    if let Member::Command { name, .. } = member {
        let variant_lines = vec![
            format!("    /// TODO: what `{name}` asks for."),
            format!("    {name},"),
        ];
        edits.push((commands.1, variant_lines.clone()));
        snippets.push((
            format!("in `pub enum {command_enum}`"),
            variant_lines.join("\n"),
        ));
    }
    if new_event {
        let variant_lines = vec![
            format!("    /// TODO: what `{event}` records."),
            format!("    {event},"),
        ];
        snippets.push((
            format!("in `pub enum {event_enum}`"),
            variant_lines.join("\n"),
        ));
        match events {
            Some((_, end)) => edits.push((end, variant_lines)),
            None => missing.push(format!("`pub enum {event_enum}`")),
        }
        let arm = |indent: &str| {
            vec![
                format!("{indent}{event_enum}::{event} => {{"),
                format!("{indent}    // TODO: apply `{event}` to the state."),
                format!("{indent}}}"),
            ]
        };
        snippets.push((
            "in `evolve`, `match event {`".to_owned(),
            arm("").join("\n"),
        ));
        match match_after(&lines, "fn evolve(", "match event {") {
            Some((at, indent)) => edits.push((at + 1, arm(&format!("{indent}    ")))),
            None => missing.push("`match event {` in `fn evolve`".to_owned()),
        }
    }
    if let Member::Command { name, .. } = member {
        let arm = |indent: &str| {
            vec![
                format!("{indent}{command_enum}::{name} => {{"),
                format!(
                    "{indent}    // TODO: return a declared error when `{name}` is not allowed."
                ),
                format!("{indent}    Ok(vec![{event_enum}::{event}])"),
                format!("{indent}}}"),
            ]
        };
        snippets.push((
            "in `decide`, `match command {`".to_owned(),
            arm("").join("\n"),
        ));
        match match_after(&lines, "fn decide(", "match command {") {
            Some((at, indent)) => edits.push((at + 1, arm(&format!("{indent}    ")))),
            None => missing.push("`match command {` in `fn decide`".to_owned()),
        }

        let declare = format!(
            ".command(CommandDecl::new({command_enum}::{}).emits([{event_enum}::{}]))",
            screaming_snake(name),
            screaming_snake(event)
        );
        snippets.push(("in `declaration()`".to_owned(), declare.clone()));
        match find_after(&lines, "fn declaration(", |line| {
            line.trim_start().starts_with(".command_docs_of::<")
        }) {
            Some(at) => {
                let indent = indent_of(&lines[at]);
                edits.push((at, vec![format!("{indent}{declare}")]));
            }
            None => missing.push("`.command_docs_of::<..>()` in `fn declaration`".to_owned()),
        }

        let scenario = |indent: &str| {
            vec![
                format!("{indent}Self::scenario(\"TODO {name}: describe the behaviour\")"),
                format!("{indent}    .when({command_enum}::{name})"),
                format!("{indent}    .then_events([{event_enum}::{event}]),"),
            ]
        };
        snippets.push((
            "in `scenarios()`, `vec![`".to_owned(),
            scenario("").join("\n"),
        ));
        match find_after(&lines, "fn scenarios(", |line| {
            line.trim_end().ends_with("vec![")
        }) {
            Some(at) => {
                let indent = format!("{}    ", indent_of(&lines[at]));
                edits.push((at + 1, scenario(&indent)));
            }
            None => missing.push("`vec![` in `fn scenarios`".to_owned()),
        }
    }

    if !missing.is_empty() {
        return Ok(Plan::Manual { missing, snippets });
    }
    edits.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    for (at, insert) in edits {
        lines.splice(at..at, insert);
    }
    let mut updated = lines.join("\n");
    if source.ends_with('\n') {
        updated.push('\n');
    }
    Ok(Plan::Edited(updated))
}

/// `(first line after "pub enum <name> {", index of its closing "}")`.
fn enum_body(lines: &[String], name: &str) -> Option<(usize, usize)> {
    let open = format!("pub enum {name} {{");
    let start = lines.iter().position(|line| line.trim() == open)? + 1;
    let end = start + lines[start..].iter().position(|line| line == "}")?;
    Some((start, end))
}

/// How variant `name` is written in an enum body, or `None` when it is not there.
fn variant_shape(body: &[String], name: &str) -> Option<Shape> {
    body.iter().find_map(|line| {
        let rest = line.strip_prefix("    ")?.strip_prefix(name)?;
        match rest.trim_start().chars().next() {
            Some(',') | None => Some(Shape::Unit),
            Some('{' | '(') => Some(Shape::Fields),
            _ => None,
        }
    })
}

/// The first line after the line containing `function` that satisfies `wanted`.
fn find_after(lines: &[String], function: &str, wanted: impl Fn(&str) -> bool) -> Option<usize> {
    let start = lines.iter().position(|line| line.contains(function))?;
    lines[start..]
        .iter()
        .position(|line| wanted(line))
        .map(|offset| start + offset)
}

/// The `match` line in `function` and its indentation.
fn match_after(lines: &[String], function: &str, matched: &str) -> Option<(usize, String)> {
    let at = find_after(lines, function, |line| line.trim() == matched)?;
    Some((at, indent_of(&lines[at]).to_owned()))
}

fn indent_of(line: &str) -> &str {
    &line[..line.len() - line.trim_start().len()]
}

#[cfg(test)]
mod tests {
    use super::{Member, Plan, plan, screaming_snake};

    /// The aggregate `cargo triad add aggregate Invoice` writes.
    fn invoice() -> String {
        include_str!("../templates/add/aggregate.rs.tmpl")
            .replace("{{Agg}}", "Invoice")
            .replace("{{agg}}", "invoice")
    }

    fn edited(source: &str, member: &Member) -> String {
        match plan(source, "Invoice", member).expect("planned") {
            Plan::Edited(text) => text,
            Plan::Manual { missing, .. } => panic!("missing anchors: {missing:?}"),
        }
    }

    fn command(name: &str, emits: &str) -> Member {
        Member::Command {
            name: name.into(),
            emits: emits.into(),
        }
    }

    #[test]
    fn constants_follow_the_variants_derive() {
        assert_eq!(screaming_snake("Archive"), "ARCHIVE");
        assert_eq!(screaming_snake("MarkPaid"), "MARK_PAID");
    }

    #[test]
    fn a_command_with_a_new_event_adds_every_part() {
        let out = edited(&invoice(), &command("Archive", "Archived"));
        for part in [
            "    /// TODO: what `Archive` asks for.\n    Archive,\n}",
            "    /// TODO: what `Archived` records.\n    Archived,\n}",
            "        match command {\n            InvoiceCommand::Archive => {\n",
            "                Ok(vec![InvoiceEvent::Archived])\n            }\n",
            "        match event {\n            InvoiceEvent::Archived => {\n                // TODO: apply `Archived` to the state.\n            }\n",
            "            .command(CommandDecl::new(InvoiceCommand::ARCHIVE).emits([InvoiceEvent::ARCHIVED]))\n            .command_docs_of::<C>()",
            "        vec![\n            Self::scenario(\"TODO Archive: describe the behaviour\")\n                .when(InvoiceCommand::Archive)\n                .then_events([InvoiceEvent::Archived]),\n",
        ] {
            assert!(out.contains(part), "missing:\n{part}\nin:\n{out}");
        }
    }

    #[test]
    fn a_unit_event_is_reused_and_an_event_with_fields_is_refused() {
        let with_event = edited(
            &invoice(),
            &Member::Event {
                name: "Archived".into(),
            },
        );
        assert!(with_event.contains("    Archived,\n}"), "{with_event}");
        let out = edited(&with_event, &command("Archive", "Archived"));
        assert_eq!(out.matches("    Archived,\n").count(), 1, "{out}");
        assert_eq!(
            out.matches("InvoiceEvent::Archived => {").count(),
            1,
            "{out}"
        );

        let error = plan(&invoice(), "Invoice", &command("Rename", "Created")).unwrap_err();
        assert!(error.contains("has fields"), "{error}");
    }

    #[test]
    fn a_name_that_is_taken_is_refused() {
        let error = plan(&invoice(), "Invoice", &command("Create", "Made")).unwrap_err();
        assert!(error.contains("exists already"), "{error}");
        let error = plan(
            &invoice(),
            "Invoice",
            &Member::Event {
                name: "Created".into(),
            },
        )
        .unwrap_err();
        assert!(error.contains("exists already"), "{error}");
    }

    #[test]
    fn another_layout_gets_snippets_and_no_edit() {
        let source = invoice().replace(
            "        match command {",
            "        match (self.created, command) {",
        );
        let Plan::Manual { missing, snippets } =
            plan(&source, "Invoice", &command("Archive", "Archived")).unwrap()
        else {
            panic!("edited a file without `match command {{`");
        };
        assert_eq!(missing, ["`match command {` in `fn decide`"]);
        assert_eq!(snippets.len(), 6, "{snippets:?}");
    }
}
