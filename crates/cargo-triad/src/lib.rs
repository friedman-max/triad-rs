#![doc = include_str!("../README.md")]
//!
//! `cargo triad`: the Cargo external subcommand for triad-rs projects.
//!
//! Cargo turns `cargo triad <args>` into `cargo-triad triad <args>` (documented in the Cargo
//! Book, "Custom subcommands"). This crate then does one of three things:
//!
//! - `new <name>`: scaffold a standalone project ([`scaffold`]);
//! - `add aggregate <Name>`: generate an aggregate module and register it ([`add`]);
//! - `add component <name>`: generate a gallery component in the web app ([`add`]);
//! - `add command|event`: add a command or an event to an aggregate ([`member`]);
//! - `dev`: rerun the gate on every change and keep the server running ([`dev`]);
//! - `doctor`: check the toolchain and the project wiring ([`project::doctor`]);
//! - anything else (`describe`, `check`, `query`, ...): find the project's model binary,
//!   build it, and run it with the same arguments and exit code ([`project::run_model`]).
//!   Passing everything through means new `triad-cli` commands work without a new
//!   `cargo-triad` release.

pub mod add;
pub mod dev;
pub mod member;
pub mod project;
pub mod scaffold;

use std::path::PathBuf;
use std::process::ExitCode;

/// Exit code for a usage or setup error (same meaning as the model binary's `2`).
pub const EXIT_USAGE: u8 = 2;
/// Exit code when the project (or the model binary) did not compile, as in Cargo.
pub const EXIT_BUILD_FAILED: u8 = 101;

const HELP: &str = "\
cargo triad: scaffold a triad-rs project and run its model gate

USAGE
  cargo triad new <name> [--with http[,postgres][,web]] [source options]
                                         create ./<name> (a standalone project)
  cargo triad add aggregate <Name> [--state-stored]
                                         write src/<name>.rs and register it in src/lib.rs
  cargo triad add command <Aggregate> <Command> --emits <Event>
                                         add a command, its decide arm, declaration and a TODO scenario
  cargo triad add event <Aggregate> <Event>
                                         add an event and its evolve arm
  cargo triad add component <name>       write src/components/<name>.rs in the web app and list it in gallery()
  cargo triad doctor [--build]              check the toolchain and the project wiring
  cargo triad dev [--no-server] [--strict]  rerun the gate on every change; restart the web app or server
  cargo triad [-p PKG] [--workspace] <command> [args]
                                         run one model binary, or every one with --workspace:
      cargo triad describe [--json] [--aggregate NAME] [--no-schemas]
      cargo triad check [--json] [--strict] [--against FILE]
      cargo triad describe --openapi | --mermaid
      cargo triad query uncovered_commands | scenarios_for AGG.COMMAND | ui_for AGG.COMMAND | list_aggregates
      cargo triad mcp                     an MCP server on stdio (describe, check, query as tools)
  cargo triad --version

`new` source options (where the generated project gets triad-rs-core / triad-rs-cli, imported as triad-core / triad-cli):
  (default)              crates.io, pinned to this cargo-triad's version (=X.Y.Z)
  --version VERSION      crates.io requirement; a bare X.Y.Z is pinned as =X.Y.Z
  --git URL              git dependency (default URL: https://github.com/justhamade/triad-rs)
  --branch B | --tag T | --rev SHA   pin the git dependency

Exit codes: 0 ok, 1 the gate failed, 2 usage or setup error, 101 the project did not compile.
The model binary is `[package.metadata.triad] bin = \"..\"`, else a bin named `triad`, else the
only bin of a package named `*-triad`. In a workspace with several, pick one with `-p PKG`
or run every one with `--workspace`.
";

/// Runs `cargo triad`. `args` excludes the program name; a leading `triad` (added by Cargo) is
/// dropped.
pub fn run(args: Vec<String>) -> ExitCode {
    let mut args: Vec<String> = args;
    if args.first().is_some_and(|a| a == "triad") {
        args.remove(0);
    }
    match dispatch(args) {
        Ok(code) => ExitCode::from(code),
        Err(message) => {
            eprintln!("cargo triad: {message}");
            ExitCode::from(EXIT_USAGE)
        }
    }
}

fn dispatch(mut args: Vec<String>) -> Result<u8, String> {
    // Global options come before the command; everything after the command belongs to it.
    let mut package: Option<String> = None;
    let mut manifest_path: Option<PathBuf> = None;
    loop {
        match args.first().map(String::as_str) {
            Some("-p" | "--package") => {
                args.remove(0);
                if args.is_empty() {
                    return Err("`--package` needs a value".into());
                }
                package = Some(args.remove(0));
            }
            Some("--manifest-path") => {
                args.remove(0);
                if args.is_empty() {
                    return Err("`--manifest-path` needs a value".into());
                }
                manifest_path = Some(PathBuf::from(args.remove(0)));
            }
            _ => break,
        }
    }
    let Some(command) = args.first().cloned() else {
        print!("{HELP}");
        return Err("missing command (see above)".into());
    };
    let rest = &args[1..];
    match command.as_str() {
        "--help" | "-h" | "help" if rest.is_empty() => {
            print!("{HELP}");
            Ok(0)
        }
        "--version" | "-V" | "version" => {
            println!("cargo-triad {}", env!("CARGO_PKG_VERSION"));
            Ok(0)
        }
        "new" => scaffold::run(rest),
        "add" => add::run(rest, package.as_deref(), manifest_path.as_deref()),
        "dev" => dev::run(rest, package.as_deref(), manifest_path.as_deref()),
        "doctor" => project::doctor(rest, package.as_deref(), manifest_path.as_deref()),
        _ => {
            let workspace = args.iter().any(|arg| arg == "--workspace");
            if workspace && package.is_some() {
                return Err("`--workspace` cannot be combined with `-p` / `--package`".into());
            }
            if workspace {
                let forwarded: Vec<String> = args
                    .iter()
                    .filter(|arg| arg.as_str() != "--workspace")
                    .cloned()
                    .collect();
                return project::run_all(&forwarded, manifest_path.as_deref());
            }
            project::run_model(&args, package.as_deref(), manifest_path.as_deref())
        }
    }
}
