//! Finding a project's model binary, building and running it, and `cargo triad doctor`.

use std::ffi::OsString;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::{EXIT_BUILD_FAILED, EXIT_USAGE};

/// Oldest rustc that triad-core supports.
pub const MIN_RUSTC: (u32, u32, u32) = (1, 85, 0);

/// The model binary of a package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// Cargo package name.
    pub package: String,
    /// Binary target name.
    pub bin: String,
    /// Directory holding the package's `Cargo.toml`.
    pub dir: PathBuf,
}

fn cargo() -> OsString {
    std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into())
}

fn metadata(manifest_path: Option<&Path>) -> Result<Value, String> {
    let mut cmd = Command::new(cargo());
    cmd.args(["metadata", "--no-deps", "--format-version", "1"]);
    if let Some(path) = manifest_path {
        cmd.arg("--manifest-path").arg(path);
    }
    let out = cmd
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("could not run cargo: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "cargo could not read the project here:\n{}\nCreate a project with \
             `cargo triad new <name>`, or cd into an existing triad project",
            err.trim_end()
        ));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("unreadable cargo metadata: {e}"))
}

/// The model-binary candidates in `metadata` (packages that declare or follow the convention).
#[must_use]
pub fn candidates(metadata: &Value) -> Vec<Target> {
    let mut found = Vec::new();
    for package in metadata["packages"].as_array().into_iter().flatten() {
        let name = package["name"].as_str().unwrap_or_default();
        let manifest = Path::new(package["manifest_path"].as_str().unwrap_or_default());
        let bins: Vec<&str> = package["targets"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|t| {
                t["kind"]
                    .as_array()
                    .is_some_and(|k| k.iter().any(|k| k == "bin"))
            })
            .filter_map(|t| t["name"].as_str())
            .collect();
        let declared = package["metadata"]["triad"]["bin"].as_str();
        let uses_triad_cli = package["dependencies"]
            .as_array()
            .is_some_and(|d| d.iter().any(|d| d["name"] == "triad-rs-cli"));
        let bin = match declared {
            Some(bin) => Some(bin),
            None if bins.contains(&"triad") => Some("triad"),
            None if name.ends_with("-triad") && uses_triad_cli && bins.len() == 1 => Some(bins[0]),
            None => None,
        };
        if let Some(bin) = bin {
            found.push(Target {
                package: name.to_owned(),
                bin: bin.to_owned(),
                dir: manifest.parent().unwrap_or(Path::new(".")).to_path_buf(),
            });
        }
    }
    found
}

/// Picks the target to run.
///
/// # Errors
/// No candidate, an unknown `--package`, or several candidates with none containing `cwd`.
pub fn select(
    candidates: &[Target],
    requested: Option<&str>,
    cwd: &Path,
) -> Result<Target, String> {
    if let Some(name) = requested {
        return candidates
            .iter()
            .find(|t| t.package == name)
            .cloned()
            .ok_or_else(|| {
                let known: Vec<_> = candidates.iter().map(|t| t.package.as_str()).collect();
                format!(
                    "package `{name}` has no triad model binary (candidates: {})",
                    if known.is_empty() {
                        "none".to_owned()
                    } else {
                        known.join(", ")
                    }
                )
            });
    }
    match candidates {
        [] => Err(
            "no triad model binary found. Add `[package.metadata.triad] bin = \"triad\"` \
                   to Cargo.toml and a `src/bin/triad.rs` that calls \
                   `triad_cli::run(my_crate::app(), std::env::args().skip(1))`; or create a \
                   project with `cargo triad new <name>`"
                .into(),
        ),
        [only] => Ok(only.clone()),
        many => {
            let mut inside: Vec<&Target> =
                many.iter().filter(|t| cwd.starts_with(&t.dir)).collect();
            inside.sort_by_key(|t| std::cmp::Reverse(t.dir.components().count()));
            match inside.first() {
                Some(target)
                    if inside.get(1).is_none_or(|next| {
                        next.dir.components().count() < target.dir.components().count()
                    }) =>
                {
                    Ok((*target).clone())
                }
                _ => Err(format!(
                    "several triad model binaries found: {}. Run from inside one package, \
                     choose with `cargo triad -p <package> <command>`, or run every app with \
                     `cargo triad --workspace <command>`",
                    many.iter()
                        .map(|t| t.package.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )),
            }
        }
    }
}

/// Finds the model binary target: `-p PKG`, else the package of the current directory, else the
/// only candidate.
///
/// # Errors
/// No project, no model binary, or several and none picked.
pub fn locate(package: Option<&str>, manifest_path: Option<&Path>) -> Result<Target, String> {
    let meta = metadata(manifest_path)?;
    let cwd = std::env::current_dir().map_err(|e| format!("cannot read the current dir: {e}"))?;
    let cwd = cwd.canonicalize().unwrap_or(cwd);
    let mut found = candidates(&meta);
    for target in &mut found {
        target.dir = target
            .dir
            .canonicalize()
            .unwrap_or_else(|_| target.dir.clone());
    }
    select(&found, package, &cwd)
}

/// Finds the web app package (one that depends on `triad-rs-web`): `-p PKG`, else the package of
/// the current directory, else the only one. Returns its directory.
///
/// # Errors
/// No project, no web package, or several and none picked.
pub fn locate_web(package: Option<&str>, manifest_path: Option<&Path>) -> Result<PathBuf, String> {
    let meta = metadata(manifest_path)?;
    let cwd = std::env::current_dir().map_err(|e| format!("cannot read the current dir: {e}"))?;
    let cwd = cwd.canonicalize().unwrap_or(cwd);
    let web: Vec<(String, PathBuf)> = web_packages(&meta)
        .into_iter()
        .map(|(name, dir)| {
            let dir = dir.canonicalize().unwrap_or(dir);
            (name, dir)
        })
        .collect();
    if let Some(wanted) = package {
        return web
            .into_iter()
            .find(|(name, _)| name == wanted)
            .map(|(_, dir)| dir)
            .ok_or_else(|| format!("`{wanted}` is not a package that depends on triad-rs-web"));
    }
    if let Some((_, dir)) = web.iter().find(|(_, dir)| cwd.starts_with(dir)) {
        return Ok(dir.clone());
    }
    match web.as_slice() {
        [(_, dir)] => Ok(dir.clone()),
        [] => Err(
            "no package here depends on triad-rs-web; components live in a web app \
                   (`cargo triad new <name> --with web`)"
                .to_owned(),
        ),
        several => Err(format!(
            "several web packages; pick one with -p: {}",
            several
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// Packages in `metadata` that depend on `triad-rs-web`, with their directories.
#[must_use]
pub fn web_packages(metadata: &Value) -> Vec<(String, PathBuf)> {
    metadata["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|package| {
            package["dependencies"]
                .as_array()
                .is_some_and(|d| d.iter().any(|d| d["name"] == "triad-rs-web"))
        })
        .map(|package| {
            let manifest = Path::new(package["manifest_path"].as_str().unwrap_or_default());
            (
                package["name"].as_str().unwrap_or_default().to_owned(),
                manifest.parent().unwrap_or(Path::new(".")).to_path_buf(),
            )
        })
        .collect()
}

/// Builds the target's binary and returns its path.
///
/// # Errors
/// `Err((exit_code, message))`: the build failed (101), or cargo gave no executable.
pub fn build(target: &Target) -> Result<PathBuf, (u8, String)> {
    let mut cmd = Command::new(cargo());
    cmd.args(["build", "--package", &target.package, "--bin", &target.bin])
        .arg("--manifest-path")
        .arg(target.dir.join("Cargo.toml"))
        .arg("--message-format=json");
    // On a terminal show Cargo's progress (a first build takes a while); otherwise stay quiet
    // so output is deterministic. Compiler errors are always shown (on stderr).
    if !std::io::stderr().is_terminal() {
        cmd.arg("--quiet");
    }
    let out = cmd
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| (EXIT_USAGE, format!("could not run cargo build: {e}")))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    // Show rustc's own rendering of every diagnostic (stderr), and note whether any was an error.
    let mut compile_error = false;
    for line in stdout.lines() {
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if message["reason"] == "compiler-message" {
            if let Some(rendered) = message["message"]["rendered"].as_str() {
                eprint!("{rendered}");
            }
            compile_error |= message["message"]["level"] == "error";
        }
    }
    if !out.status.success() {
        // Only a rustc error means "the project did not compile". Anything else (a failed
        // fetch or git authentication, a missing bin target) is a setup problem.
        return Err(if compile_error {
            (
                EXIT_BUILD_FAILED,
                format!(
                    "building `{}` (package `{}`) failed; fix the compiler errors above",
                    target.bin, target.package
                ),
            )
        } else {
            (
                EXIT_USAGE,
                format!(
                    "cargo could not build `{}` (package `{}`) and reported no compiler error: \
                     see Cargo's message above (a dependency fetch or git authentication \
                     failure, a missing `bin` target?). `cargo triad doctor --build` checks the setup",
                    target.bin, target.package
                ),
            )
        });
    }
    let mut exe = None;
    for line in stdout.lines() {
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let is_bin_artifact = message["reason"] == "compiler-artifact"
            && message["target"]["name"] == target.bin.as_str()
            && message["target"]["kind"]
                .as_array()
                .is_some_and(|k| k.iter().any(|k| k == "bin"));
        if is_bin_artifact {
            if let Some(path) = message["executable"].as_str() {
                exe = Some(PathBuf::from(path));
            }
        }
    }
    exe.ok_or_else(|| {
        (
            EXIT_USAGE,
            format!("cargo built `{}` but reported no executable", target.bin),
        )
    })
}

/// Builds and runs the model binary with `args`, returning its exit code.
///
/// # Errors
/// Setup errors (no project, no binary, cannot spawn); build failures are returned as `Ok(101)`
/// after printing the message.
pub fn run_model(
    args: &[String],
    package: Option<&str>,
    manifest_path: Option<&Path>,
) -> Result<u8, String> {
    let target = locate(package, manifest_path)?;
    let exe = match build(&target) {
        Ok(exe) => exe,
        Err((code, message)) => {
            eprintln!("cargo triad: {message}");
            return Ok(code);
        }
    };
    let status = Command::new(&exe)
        .args(args)
        .status()
        .map_err(|e| format!("could not run {}: {e}", exe.display()))?;
    Ok(exit_code(status))
}

/// Builds and runs every model binary with `args`, returning the worst exit code.
///
/// Each binary runs with its package directory as the working directory, so
/// `check --against triad.model.json` resolves that file inside the package.
///
/// # Errors
/// Setup errors (no project, no binary, cannot spawn). A failed build is an exit code, not an error.
pub fn run_all(args: &[String], manifest_path: Option<&Path>) -> Result<u8, String> {
    let meta = metadata(manifest_path)?;
    let found = candidates(&meta);
    if found.is_empty() {
        return Err(
            "no triad model binary found. Add `[package.metadata.triad] bin = \"triad\"` \
             to Cargo.toml, or create a project with `cargo triad new <name>`"
                .into(),
        );
    }
    let mut worst = 0u8;
    for target in &found {
        println!("== {} ==", target.package);
        let exe = match build(target) {
            Ok(exe) => exe,
            Err((code, message)) => {
                eprintln!("cargo triad: {message}");
                worst = worse(worst, code);
                continue;
            }
        };
        let status = Command::new(&exe)
            .args(args)
            .current_dir(&target.dir)
            .status()
            .map_err(|e| format!("could not run {}: {e}", exe.display()))?;
        worst = worse(worst, exit_code(status));
    }
    Ok(worst)
}

fn worse(current: u8, next: u8) -> u8 {
    fn rank(code: u8) -> u8 {
        match code {
            0 => 0,
            1 => 1,
            101 => 3,
            _ => 2,
        }
    }
    if rank(next) > rank(current) {
        next
    } else {
        current
    }
}

#[cfg(unix)]
fn exit_code(status: std::process::ExitStatus) -> u8 {
    use std::os::unix::process::ExitStatusExt;
    status.code().map_or_else(
        || 128 + u8::try_from(status.signal().unwrap_or(1)).unwrap_or(1),
        |c| u8::try_from(c).unwrap_or(1),
    )
}

#[cfg(not(unix))]
fn exit_code(status: std::process::ExitStatus) -> u8 {
    status.code().map_or(1, |c| u8::try_from(c).unwrap_or(1))
}

/// Parses `rustc 1.85.0 (hash date)` / `cargo 1.85.0 ...` into `(major, minor, patch)`.
#[must_use]
pub fn parse_version(output: &str) -> Option<(u32, u32, u32)> {
    let version = output.split_whitespace().nth(1)?;
    let mut parts = version
        .split(['.', '-', '+'])
        .map(|p| p.parse::<u32>().ok());
    Some((
        parts.next()??,
        parts.next()??,
        parts.next().flatten().unwrap_or(0),
    ))
}

fn tool_version(tool: &str) -> Option<(String, (u32, u32, u32))> {
    let out = Command::new(tool).arg("--version").output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    let version = parse_version(&text)?;
    Some((text, version))
}

struct Report {
    problems: usize,
}

impl Report {
    fn ok(message: &str) {
        println!("ok    {message}");
    }
    fn warn(message: &str) {
        println!("warn  {message}");
    }
    fn fail(&mut self, message: &str) {
        self.problems += 1;
        println!("FAIL  {message}");
    }
}

/// `cargo triad doctor [--build]`: prints one line per check; exit 1 when a check fails.
///
/// # Errors
/// Unknown options.
pub fn doctor(
    args: &[String],
    package: Option<&str>,
    manifest_path: Option<&Path>,
) -> Result<u8, String> {
    let mut build_too = false;
    for arg in args {
        match arg.as_str() {
            "--build" => build_too = true,
            other => return Err(format!("unknown option `{other}` for `doctor`")),
        }
    }
    let mut report = Report { problems: 0 };
    println!("cargo-triad {}", env!("CARGO_PKG_VERSION"));

    match tool_version("rustc") {
        Some((text, version)) if version >= MIN_RUSTC => {
            Report::ok(&format!("{text} (triad-rs needs 1.85 or newer)"));
        }
        Some((text, _)) => report.fail(&format!(
            "{text} is older than 1.85; run `rustup update stable`"
        )),
        None => report.fail("rustc not found; install Rust from https://rustup.rs"),
    }
    match tool_version("cargo") {
        Some((text, _)) => Report::ok(&text),
        None => report.fail("cargo not found; install Rust from https://rustup.rs"),
    }
    if tool_version("rustup").is_some() {
        Report::ok("rustup found");
    } else {
        Report::warn("rustup not found (fine if your toolchain is managed another way)");
    }

    let meta = match metadata(manifest_path) {
        Ok(meta) => meta,
        Err(message) => {
            report.fail(&message);
            return Ok(finish(&report));
        }
    };
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let cwd = cwd.canonicalize().unwrap_or(cwd);
    let mut found = candidates(&meta);
    for target in &mut found {
        target.dir = target
            .dir
            .canonicalize()
            .unwrap_or_else(|_| target.dir.clone());
    }
    let target = match select(&found, package, &cwd) {
        Ok(target) => target,
        Err(message) => {
            report.fail(&message);
            return Ok(finish(&report));
        }
    };
    Report::ok(&format!(
        "model binary `{}` in package `{}` ({})",
        target.bin,
        target.package,
        target.dir.display()
    ));

    let package_json = meta["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["name"] == target.package.as_str());
    if let Some(package_json) = package_json {
        let deps = package_json["dependencies"].as_array();
        for wanted in ["triad-rs-core", "triad-rs-cli"] {
            let dep = deps.and_then(|d| d.iter().find(|d| d["name"] == wanted));
            match dep {
                Some(dep) => {
                    let source = dep["source"].as_str().map_or_else(
                        || "path".to_owned(),
                        |s| s.split('?').next().unwrap_or(s).to_owned(),
                    );
                    Report::ok(&format!("depends on {wanted} ({source})"));
                }
                None => report.fail(&format!(
                    "package `{}` does not depend on {wanted} (imported as triad-core / triad-cli)",
                    target.package
                )),
            }
        }
        let has = |name: &str| deps.is_some_and(|d| d.iter().any(|dep| dep["name"] == name));
        if has("triad-rs-web") {
            if has("maud") {
                Report::ok("web: depends on triad-rs-web and maud");
            } else {
                report.fail(
                    "web: the package uses triad-rs-web but not maud; `html!` expands to \
                     `extern crate maud`, so add `maud = \"0.27\"` to [dependencies]",
                );
            }
        }
        match package_json["rust_version"].as_str() {
            Some(declared) => {
                let declared_v = parse_version(&format!("rust {declared}"));
                let installed = tool_version("rustc").map(|(_, v)| v);
                match (declared_v, installed) {
                    (Some(d), _) if d < MIN_RUSTC => report.fail(&format!(
                        "rust-version = \"{declared}\" is below 1.85, which triad-rs-core needs"
                    )),
                    (Some(d), Some(i)) if d > i => report.fail(&format!(
                        "rust-version = \"{declared}\" is newer than the installed rustc"
                    )),
                    _ => Report::ok(&format!("rust-version = \"{declared}\"")),
                }
            }
            None => Report::warn("no rust-version in Cargo.toml (set it to \"1.85\" or newer)"),
        }
    }

    let root = Path::new(meta["workspace_root"].as_str().unwrap_or("."));
    for file in ["AGENTS.md", "CLAUDE.md"] {
        if root.join(file).exists() {
            Report::ok(&format!("{file} present"));
        } else {
            Report::warn(&format!(
                "{file} missing (instructions for AI coding agents)"
            ));
        }
    }
    if root.join(".claude/skills/using-triad/SKILL.md").exists() {
        Report::ok(".claude/skills/using-triad present");
    } else {
        Report::warn(
            ".claude/skills/using-triad missing (agent skills; `cargo triad new` creates them)",
        );
    }

    if build_too {
        match build(&target) {
            Ok(exe) => Report::ok(&format!("`{}` builds ({})", target.bin, exe.display())),
            Err((_, message)) => report.fail(&message),
        }
    } else {
        println!("info  skipped the build check (run `cargo triad doctor --build`)");
    }
    Ok(finish(&report))
}

fn finish(report: &Report) -> u8 {
    if report.problems == 0 {
        println!("doctor: no problems");
        0
    } else {
        println!("doctor: {} problem(s)", report.problems);
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn package(name: &str, dir: &str, bins: &[&str], declared: Option<&str>) -> Value {
        let mut p = json!({
            "name": name,
            "dependencies": [{"name": "triad-rs-cli"}],
            "manifest_path": format!("{dir}/Cargo.toml"),
            "targets": bins.iter().map(|b| json!({"name": b, "kind": ["bin"]})).collect::<Vec<_>>(),
        });
        if let Some(bin) = declared {
            p["metadata"] = json!({"triad": {"bin": bin}});
        }
        p
    }

    #[test]
    fn versions_parse() {
        assert_eq!(
            parse_version("rustc 1.100.1 (abc 2026-11-25)"),
            Some((1, 100, 1))
        );
        assert_eq!(parse_version("cargo 1.85.0-nightly (x)"), Some((1, 85, 0)));
        assert_eq!(parse_version("rust 1.88"), Some((1, 88, 0)));
        assert_eq!(parse_version("nonsense"), None);
    }

    #[test]
    fn candidates_follow_the_three_rules() {
        let meta = json!({"packages": [
            package("declared", "/w/a", &["x", "y"], Some("y")),
            package("conv", "/w/b", &["triad", "other"], None),
            package("bank-triad", "/w/c", &["bank-triad"], None),
            package("plain", "/w/d", &["plain"], None),
            package("two-triad", "/w/e", &["a", "b"], None),
            json!({"name": "cargo-triad", "manifest_path": "/w/f/Cargo.toml",
                   "dependencies": [{"name": "serde_json"}],
                   "targets": [{"name": "cargo-triad", "kind": ["bin"]}]}),
        ]});
        let found = candidates(&meta);
        let pairs: Vec<_> = found
            .iter()
            .map(|t| (t.package.as_str(), t.bin.as_str()))
            .collect();
        assert_eq!(
            pairs,
            [
                ("declared", "y"),
                ("conv", "triad"),
                ("bank-triad", "bank-triad")
            ]
        );
    }

    #[test]
    fn selection_prefers_the_package_containing_the_cwd() {
        let t = |name: &str, dir: &str| Target {
            package: name.into(),
            bin: "triad".into(),
            dir: PathBuf::from(dir),
        };
        let all = [t("a", "/w/a"), t("b", "/w/b")];
        assert_eq!(
            select(&all, None, Path::new("/w/b/src")).unwrap().package,
            "b"
        );
        assert!(
            select(&all, None, Path::new("/w"))
                .unwrap_err()
                .contains("-p <package>")
        );
        assert_eq!(
            select(&all, Some("a"), Path::new("/w")).unwrap().package,
            "a"
        );
        assert!(
            select(&all, Some("zzz"), Path::new("/w"))
                .unwrap_err()
                .contains("candidates: a, b")
        );
        assert!(
            select(&[], None, Path::new("/w"))
                .unwrap_err()
                .contains("package.metadata.triad")
        );
        assert_eq!(
            select(&all[..1], None, Path::new("/elsewhere"))
                .unwrap()
                .package,
            "a"
        );
    }
}
