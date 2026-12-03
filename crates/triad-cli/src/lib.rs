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

use serde::Serialize;
use triad_core::{App, CheckOptions, check};

const USAGE: &str = "\
triad <command>

  describe [--json] [--aggregate NAME] [--no-schemas] [--no-locations]
                                   print the model catalog (schemas dominate its size;
                                   --no-locations gives the committable form)
  check [--json] [--strict]        run scenarios + coverage gate (exit 1 on failure)
  query list_aggregates            compact aggregate list (JSON)
  query scenarios_for AGG.COMMAND  scenarios exercising a command (JSON)
  query uncovered_commands         commands with no scenario (JSON)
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
        "check" => run_check(app, rest),
        "query" => query(app, rest),
        "help" | "--help" | "-h" => Ok(Output {
            stdout: format!("{USAGE}\n"),
            exit: 0,
        }),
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
        &["--json", "--no-schemas", "--no-locations"],
        &["--aggregate"],
        0,
    )?;
    let mut catalog = app.catalog();
    if let Some(name) = parsed.value("--aggregate") {
        catalog = catalog
            .slice_aggregate(name)
            .ok_or_else(|| format!("unknown aggregate `{name}`"))?;
    }
    if parsed.flag("--no-schemas") {
        catalog = catalog.without_schemas();
    }
    if parsed.flag("--no-locations") {
        catalog = catalog.without_locations();
    }
    if parsed.flag("--json") {
        return json_output(&catalog, 0);
    }
    let mut out = format!("{} ({})\n", catalog.app, catalog.model_hash);
    for a in catalog.list_aggregates() {
        out.push_str(&format!("- {} [{:?}]: {}\n", a.name, a.persistence, a.doc));
        out.push_str(&format!("    commands: {}\n", a.commands.join(", ")));
        out.push_str(&format!("    events:   {}\n", a.events.join(", ")));
    }
    out.push_str(&format!(
        "scenario coverage: {}\n",
        catalog.coverage.commands_with_scenarios
    ));
    Ok(Output {
        stdout: out,
        exit: 0,
    })
}

fn run_check(app: &App, args: &[String]) -> Result<Output, String> {
    let parsed = parse(args, &["--json", "--strict"], &[], 0)?;
    let report = check(
        app,
        CheckOptions {
            strict: parsed.flag("--strict"),
        },
    );
    let exit = u8::from(!report.passed);
    if parsed.flag("--json") {
        return json_output(&report, exit);
    }
    let mut out = String::new();
    for v in &report.violations {
        out.push_str(&format!("{:?} {:?}: {}\n", v.severity, v.kind, v.message));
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
        "scenarios_for" => {
            let parsed = parse(rest, &[], &[], 1)?;
            let target = parsed.positional.first().ok_or("expected AGG.COMMAND")?;
            let (aggregate, command) = target.split_once('.').ok_or("expected AGG.COMMAND")?;
            json_output(&catalog.scenarios_for(aggregate, command), 0)
        }
        other => Err(format!("unknown query `{other}`")),
    }
}
