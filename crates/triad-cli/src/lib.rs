#![doc = include_str!("../README.md")]
//!
//! Argument handling for the per-app `triad` binary.
//!
//! The binary lives in its own tiny crate (not in the domain crate, so the domain crate never
//! depends on CLI/MCP/async dependencies):
//!
//! ```ignore
//! fn main() -> std::process::ExitCode {
//!     triad_cli::run(my_domain::app(), std::env::args().skip(1))
//! }
//! ```
//!
//! M0 parses arguments by hand to keep compile times low, but strictly: unknown flags, missing
//! values and stray arguments are errors (exit code 2), because agents mistype flags.

use std::process::ExitCode;

pub mod mcp;

use serde::Serialize;
use triad_core::{App, CheckOptions, check};

const USAGE: &str = "\
triad <command>

  describe [--json] [--aggregate NAME] [--no-schemas] [--no-locations]
                                   print the model catalog (schemas dominate its size;
                                   --no-locations gives the committable form)
  describe --openapi               OpenAPI 3.1 document of the triad-http routes (JSON)
  describe --mermaid               Mermaid flowchart: commands, events, errors
  test [--json] [--strict] [--all-results]
                                   run every scenario, including block behaviors
                                   (same gate as check; command routes are checked
                                   against the status their rejection declares)
  check [--json] [--strict] [--all-results] [--against FILE] [--no-auto-migrate]
                                   run scenarios + coverage gate (exit 1 on failure);
                                   --against compares stored events to a committed catalog
                                   (triad.model.json) and fails on a breaking change;
                                   a changed projection row warns, and says way 1 or way 2;
                                   way 1 is off unless TRIAD_PROJECTION_AUTO_MIGRATE=1 (the
                                   runner's default); --no-auto-migrate forces it off and
                                   includes the SQL way 1 would run;
                                   --json lists only failing scenarios unless --all-results
  query list_aggregates            compact aggregate list (JSON)
  query list_projections           declared projections (JSON)
  query list_queries               declared queries (JSON)
  query scenarios_for AGG.COMMAND  scenarios exercising a command (JSON)
  query uncovered_commands         commands with no scenario (JSON)
  query ui_for AGG.COMMAND [--ui FILE]
                                   the forms, views and live routes that use a command,
                                   from the web crate's triad.ui.json (found under the
                                   current directory, or FILE), plus the live queries
                                   its events reach (JSON)
  mcp                              serve describe/check/query to an AI agent over MCP (stdio)
";

/// What a command produced, separated from printing so it can be tested.
#[derive(Debug)]
pub struct Output {
    /// Text for stdout.
    pub stdout: String,
    /// Process exit code (0 ok, 1 check failed, 2 usage error).
    pub exit: u8,
}

/// Runs the CLI against `app`, printing to stdout/stderr. `args` excludes the program name.
pub fn run(app: App, args: impl IntoIterator<Item = String>) -> ExitCode {
    let args: Vec<String> = args.into_iter().collect();
    if args.first().map(String::as_str) == Some("mcp") {
        if let Err(message) = parse(&args[1..], &[], &[], 0) {
            eprintln!("error: {message}\n\n{USAGE}");
            return ExitCode::from(2);
        }
        let stdin = std::io::stdin();
        let stdout = std::io::stdout();
        return match mcp::serve(&app, stdin.lock(), stdout.lock()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("error: mcp: {error}");
                ExitCode::from(1)
            }
        };
    }
    match execute(&app, &args) {
        Ok(output) => {
            print!("{}", output.stdout);
            ExitCode::from(output.exit)
        }
        Err(message) => {
            eprintln!("error: {message}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// Executes a command and returns its output instead of printing it.
///
/// # Errors
/// Returns a usage error message for unknown commands, unknown flags, or missing values.
pub fn execute(app: &App, args: &[String]) -> Result<Output, String> {
    let (command, rest) = args.split_first().ok_or("missing command")?;
    match command.as_str() {
        "describe" => describe(app, rest),
        "check" | "test" => run_check(app, rest),
        "query" => query(app, rest),
        "mcp" => {
            Err("`mcp` talks MCP over stdin/stdout; run it through `triad_cli::run`".to_owned())
        }
        "help" | "--help" | "-h" => {
            parse(rest, &[], &[], 0)?;
            Ok(Output {
                stdout: format!("{USAGE}\n"),
                exit: 0,
            })
        }
        other => Err(format!("unknown command `{other}`")),
    }
}

/// Strictly parsed arguments.
struct Parsed {
    flags: Vec<String>,
    values: Vec<(String, String)>,
    positional: Vec<String>,
}

impl Parsed {
    fn flag(&self, name: &str) -> bool {
        self.flags.iter().any(|f| f == name)
    }
    fn value(&self, name: &str) -> Option<&str> {
        self.values
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

fn parse(
    args: &[String],
    flags: &[&str],
    values: &[&str],
    max_positional: usize,
) -> Result<Parsed, String> {
    let mut parsed = Parsed {
        flags: Vec::new(),
        values: Vec::new(),
        positional: Vec::new(),
    };
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if flags.contains(&arg.as_str()) {
            parsed.flags.push(arg.clone());
        } else if values.contains(&arg.as_str()) {
            let value = iter.next().filter(|v| !v.starts_with("--"));
            let value = value.ok_or_else(|| format!("`{arg}` needs a value"))?;
            if parsed.values.iter().any(|(k, _)| k == arg) {
                return Err(format!("`{arg}` given more than once"));
            }
            parsed.values.push((arg.clone(), value.clone()));
        } else if arg.starts_with('-') {
            return Err(format!("unknown flag `{arg}`"));
        } else {
            parsed.positional.push(arg.clone());
        }
    }
    if parsed.positional.len() > max_positional {
        return Err(format!(
            "unexpected argument `{}`",
            parsed.positional[max_positional]
        ));
    }
    Ok(parsed)
}

fn json_output(value: &impl Serialize, exit: u8) -> Result<Output, String> {
    let mut stdout = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    stdout.push('\n');
    Ok(Output { stdout, exit })
}

fn describe(app: &App, args: &[String]) -> Result<Output, String> {
    let parsed = parse(
        args,
        &[
            "--json",
            "--no-schemas",
            "--no-locations",
            "--openapi",
            "--mermaid",
        ],
        &["--aggregate"],
        0,
    )?;
    let formats = ["--json", "--openapi", "--mermaid"]
        .iter()
        .filter(|f| parsed.flag(f))
        .count();
    if formats > 1 {
        return Err("choose one of `--json`, `--openapi` and `--mermaid`".to_owned());
    }
    let mut catalog = app.catalog();
    if let Some(name) = parsed.value("--aggregate") {
        catalog = catalog.slice_aggregate(name).ok_or_else(|| {
            let known: Vec<_> = app
                .catalog()
                .aggregates
                .iter()
                .map(|a| a.name.clone())
                .collect();
            format!(
                "unknown aggregate `{name}`; known aggregates: {}",
                known.join(", ")
            )
        })?;
    }
    if parsed.flag("--no-schemas") {
        catalog = catalog.without_schemas();
    }
    if parsed.flag("--no-locations") {
        catalog = catalog.without_locations();
    }
    if parsed.flag("--openapi") {
        if parsed.flag("--no-schemas") {
            return Err("`--openapi` needs the schemas; drop `--no-schemas`".to_owned());
        }
        let options = triad_core::openapi::Options::default();
        return json_output(&triad_core::openapi::document(&catalog, &options), 0);
    }
    if parsed.flag("--mermaid") {
        return Ok(Output {
            stdout: triad_core::mermaid::flowchart(&catalog),
            exit: 0,
        });
    }
    if parsed.flag("--json") {
        return json_output(&catalog, 0);
    }
    let mut out = format!("{} ({})\n", catalog.app, catalog.model_hash);
    for message in &catalog.registration_errors {
        out.push_str(&format!("error registration_error: {message}\n"));
    }
    for a in catalog.list_aggregates() {
        out.push_str(&format!(
            "- {} [{}]: {}\n",
            a.name,
            snake(&a.persistence),
            a.doc
        ));
        if let Some(error) = catalog
            .aggregates
            .iter()
            .find(|agg| agg.name == a.name)
            .and_then(|agg| agg.build_error.as_deref())
        {
            out.push_str(&format!("    build error: {error}\n"));
        }
        out.push_str(&format!("    commands: {}\n", a.commands.join(", ")));
        out.push_str(&format!("    events:   {}\n", a.events.join(", ")));
    }
    out.push_str(&format!(
        "scenario coverage: {}\n",
        catalog.coverage.commands_with_scenarios
    ));
    if !catalog.projections.is_empty() {
        out.push_str("projections:\n");
        for projection in &catalog.projections {
            out.push_str(&format!(
                "- {} [{}, {}, v{}]: {}\n    reads: {}\n",
                projection.name,
                snake(&projection.lifecycle),
                projection.storage,
                projection.version,
                projection.doc,
                projection.reads.join(", ")
            ));
        }
    }
    if !catalog.queries.is_empty() {
        out.push_str("queries:\n");
        for query in &catalog.queries {
            let live = if query.live { " live" } else { "" };
            out.push_str(&format!(
                "- {} {} reads {}{live}\n",
                query.name, query.route, query.projection
            ));
        }
    }
    Ok(Output {
        stdout: out,
        exit: 0,
    })
}

fn way1_note(force_off: bool, env_value: Option<&str>, from_env: bool) -> String {
    if force_off {
        return "--no-auto-migrate".to_owned();
    }
    match env_value {
        None => "TRIAD_PROJECTION_AUTO_MIGRATE unset".to_owned(),
        Some(value) if from_env => format!("TRIAD_PROJECTION_AUTO_MIGRATE={value}"),
        Some(value) => format!("TRIAD_PROJECTION_AUTO_MIGRATE={value} is not on"),
    }
}

fn run_check(app: &App, args: &[String]) -> Result<Output, String> {
    let parsed = parse(
        args,
        &["--json", "--strict", "--all-results", "--no-auto-migrate"],
        &["--against"],
        0,
    )?;
    if parsed.flag("--all-results") && !parsed.flag("--json") {
        return Err("`--all-results` only applies together with `--json`".to_owned());
    }
    let mut report = check(
        app,
        if parsed.flag("--strict") {
            CheckOptions::strict()
        } else {
            CheckOptions::lenient()
        },
    );
    if let Some(path) = parsed.value("--against") {
        let text =
            std::fs::read_to_string(path).map_err(|err| format!("--against {path}: {err}"))?;
        let previous: triad_core::Catalog = serde_json::from_str(&text)
            .map_err(|err| format!("--against {path} is not a triad catalog: {err}"))?;
        let breaking = triad_core::breaking_event_changes(&previous, &app.catalog());
        report.violations.extend(breaking);
        let force_off = parsed.flag("--no-auto-migrate");
        let env_value = std::env::var("TRIAD_PROJECTION_AUTO_MIGRATE").ok();
        let from_env = triad_core::projection_auto_migrate_enabled(env_value.as_deref());
        let mut changes =
            triad_core::projection_changes(&previous, &app.catalog(), !force_off && from_env);
        let note = way1_note(force_off, env_value.as_deref(), from_env);
        for violation in &mut changes {
            if violation.kind == triad_core::ViolationKind::ProjectionRowChanged
                && violation.message.contains("Way 1")
            {
                violation.message.push_str(&format!(" ({note})"));
            }
        }
        report.violations.extend(changes);
        let strict = parsed.flag("--strict");
        let failed = report.violations.iter().any(|violation| {
            violation.severity == triad_core::Severity::Error
                || (strict && violation.severity == triad_core::Severity::Warning)
        });
        if failed {
            report.passed = false;
        }
    }
    let exit = u8::from(!report.passed);
    if parsed.flag("--json") {
        if !parsed.flag("--all-results") {
            // Keep the output proportional to the problems, not to the number of scenarios.
            report.results.retain(|r| !r.passed);
        }
        return json_output(&report, exit);
    }
    let mut out = String::new();
    for v in &report.violations {
        out.push_str(&format!(
            "{} {}: {}\n",
            snake(&v.severity),
            snake(&v.kind),
            v.message
        ));
        if let Some(stub) = &v.stub {
            out.push_str(&format!("  stub:\n{}\n", indent(stub)));
        }
    }
    out.push_str(&format!(
        "{} scenarios, {} failed, {}\n",
        report.scenarios_run,
        report.scenarios_failed,
        if report.passed { "PASS" } else { "FAIL" }
    ));
    Ok(Output { stdout: out, exit })
}

/// The published snake_case spelling of a serde enum value (`command_without_scenario`).
fn snake(value: &impl Serialize) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(text)) => text,
        _ => "?".to_owned(),
    }
}

fn indent(text: &str) -> String {
    text.lines()
        .map(|l| format!("    {l}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn query(app: &App, args: &[String]) -> Result<Output, String> {
    let (name, rest) = args.split_first().ok_or("missing query name")?;
    let catalog = app.catalog();
    match name.as_str() {
        "list_aggregates" => {
            parse(rest, &[], &[], 0)?;
            json_output(&catalog.list_aggregates(), 0)
        }
        "uncovered_commands" => {
            parse(rest, &[], &[], 0)?;
            json_output(&catalog.uncovered_commands(), 0)
        }
        "list_projections" => {
            parse(rest, &[], &[], 0)?;
            json_output(&catalog.projections, 0)
        }
        "list_queries" => {
            parse(rest, &[], &[], 0)?;
            json_output(&catalog.queries, 0)
        }
        "scenarios_for" => {
            let parsed = parse(rest, &[], &[], 1)?;
            let target = parsed.positional.first().ok_or("expected AGG.COMMAND")?;
            let (aggregate, command) = find_command(&catalog, target)?;
            json_output(&catalog.scenarios_for(aggregate, command), 0)
        }
        "ui_for" => {
            let parsed = parse(rest, &[], &["--ui"], 1)?;
            let target = parsed.positional.first().ok_or("expected AGG.COMMAND")?;
            let file = parsed
                .values
                .iter()
                .find(|(key, _)| key == "--ui")
                .map(|(_, value)| std::path::PathBuf::from(value));
            json_output(&ui_for(&catalog, target, file)?, 0)
        }
        other => Err(format!("unknown query `{other}`")),
    }
}

/// `AGG.COMMAND` checked against the catalog, with the known names in the error.
fn find_command<'a>(
    catalog: &triad_core::Catalog,
    target: &'a str,
) -> Result<(&'a str, &'a str), String> {
    let (aggregate, command) = target.split_once('.').ok_or("expected AGG.COMMAND")?;
    let model = catalog.aggregate(aggregate).ok_or_else(|| {
        format!(
            "unknown aggregate `{aggregate}` (known: {})",
            catalog
                .aggregates
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )
    })?;
    if !model.commands.iter().any(|c| c.name == command) {
        return Err(format!(
            "unknown command `{command}` on `{aggregate}` (known: {}; names are case-sensitive)",
            model
                .commands
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    Ok((aggregate, command))
}

/// The UI slice of one command: every view that renders its form, with the page, the `POST`
/// and the live route, and every mounted live query whose projection reads an event the
/// command may emit.
fn ui_for(
    catalog: &triad_core::Catalog,
    target: &str,
    file: Option<std::path::PathBuf>,
) -> Result<serde_json::Value, String> {
    use serde_json::{Value, json};
    let (aggregate, command) = find_command(catalog, target)?;
    let manifests: Vec<(String, Value)> = match file {
        Some(path) => {
            let text = std::fs::read_to_string(&path)
                .map_err(|error| format!("read {}: {error}", path.display()))?;
            let value: Value = serde_json::from_str(&text)
                .map_err(|error| format!("{} is not JSON: {error}", path.display()))?;
            vec![(path.display().to_string(), value)]
        }
        None => find_ui_manifests(&catalog.app),
    };
    let name = format!("{aggregate}.{command}");
    let mut forms = Vec::new();
    let mut live_queries = Vec::new();
    let emits: Vec<String> = catalog
        .aggregate(aggregate)
        .and_then(|model| model.commands.iter().find(|c| c.name == command))
        .map(|c| {
            c.emits
                .iter()
                .map(|event| format!("{aggregate}.{event}"))
                .collect()
        })
        .unwrap_or_default();
    for (_, manifest) in &manifests {
        for feature in manifest["features"].as_array().into_iter().flatten() {
            for view in feature["views"].as_array().into_iter().flatten() {
                let has = view["forms"]
                    .as_array()
                    .is_some_and(|forms| forms.iter().any(|form| form == name.as_str()));
                if has {
                    let post = feature["commands"]
                        .as_str()
                        .unwrap_or_default()
                        .replace("{variant}", command);
                    forms.push(json!({
                        "aggregate": feature["aggregate"],
                        "view": view["name"],
                        "page": feature["page"],
                        "post": post,
                        "live": view["live"],
                    }));
                }
            }
        }
        for live in manifest["live_queries"].as_array().into_iter().flatten() {
            let query = catalog
                .queries
                .iter()
                .find(|query| live["query"] == query.name.as_str());
            let Some(query) = query else { continue };
            let reads = catalog
                .projections
                .iter()
                .find(|projection| projection.name == query.projection)
                .is_some_and(|projection| projection.reads.iter().any(|read| emits.contains(read)));
            if reads {
                live_queries.push(json!({
                    "query": query.name,
                    "projection": query.projection,
                    "live": live["live"],
                }));
            }
        }
    }
    let mut body = json!({
        "command": name,
        "emits": emits,
        "manifests": manifests.iter().map(|(path, _)| path).collect::<Vec<_>>(),
        "forms": forms,
        "live_queries": live_queries,
    });
    if manifests.is_empty() {
        body["note"] = json!(format!(
            "no triad.ui.json for app `{}` under this directory; a web crate writes it with \
             triad_web::assert_ui_snapshot(&web.ui_manifest(), path) in a test",
            catalog.app
        ));
    }
    Ok(body)
}

/// Every `triad.ui.json` under the current directory (four levels, skipping `target`,
/// `node_modules` and hidden directories) whose `app` is this app.
fn find_ui_manifests(app: &str) -> Vec<(String, serde_json::Value)> {
    fn walk(dir: &std::path::Path, depth: usize, out: &mut Vec<std::path::PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
        entries.sort();
        for path in entries {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            if path.is_dir() {
                if depth > 0 && !name.starts_with('.') && name != "target" && name != "node_modules"
                {
                    walk(&path, depth - 1, out);
                }
            } else if name == "triad.ui.json" {
                out.push(path);
            }
        }
    }
    let mut paths = Vec::new();
    walk(std::path::Path::new("."), 4, &mut paths);
    paths
        .into_iter()
        .filter_map(|path| {
            let value: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&path).ok()?).ok()?;
            (value["app"] == app).then(|| {
                let shown = path
                    .strip_prefix(".")
                    .unwrap_or(&path)
                    .display()
                    .to_string();
                (shown, value)
            })
        })
        .collect()
}
