//! `cargo triad dev`: rerun the gate on every change, and keep the server running.
//!
//! It polls file modification times (no watcher dependency, the same on every platform):
//! `src/`, `tests/`, `Cargo.toml` and `Cargo.lock` of the project. On a change it runs
//! `check` through the model binary and, when the project has `src/bin/server.rs`, restarts
//! `cargo run --bin server`. Stop it with Ctrl-C.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, SystemTime};

use crate::project;

/// Usage text for `cargo triad dev --help`.
pub const DEV_HELP: &str = "\
cargo triad dev: rerun the gate on every change, and keep the server running

USAGE
  cargo triad [-p PKG] dev [--no-server] [--strict]

Watches src/, tests/, Cargo.toml and Cargo.lock. After each change it runs `check` (with
`--strict` if given) and, when the project has src/bin/server.rs, restarts
`cargo run --bin server`. `--no-server` only runs the gate. Ctrl-C stops both.
";

const POLL: Duration = Duration::from_millis(400);

/// `cargo triad dev`.
///
/// # Errors
/// Usage errors and a missing project.
pub fn run(
    args: &[String],
    package: Option<&str>,
    manifest_path: Option<&Path>,
) -> Result<u8, String> {
    let mut server = true;
    let mut strict = false;
    for arg in args {
        match arg.as_str() {
            "--help" | "-h" => {
                print!("{DEV_HELP}");
                return Ok(0);
            }
            "--no-server" => server = false,
            "--strict" => strict = true,
            other => return Err(format!("unexpected argument `{other}` (see --help)")),
        }
    }
    let target = project::locate(package, manifest_path)?;
    let server = server && target.dir.join("src/bin/server.rs").exists();
    let mut check = vec!["check".to_owned()];
    if strict {
        check.push("--strict".to_owned());
    }
    let package = Some(target.package.clone());
    let mut child: Option<Child> = None;
    let mut seen = snapshot(&target.dir);
    loop {
        stop(&mut child);
        println!("\n== cargo triad check ({}) ==", target.package);
        let code = project::run_model(&check, package.as_deref(), manifest_path)?;
        if server && code != crate::EXIT_BUILD_FAILED {
            child = start_server(&target.dir);
        }
        println!("watching {} (Ctrl-C to stop)", target.dir.display());
        loop {
            std::thread::sleep(POLL);
            let exited = child
                .as_mut()
                .and_then(|running| running.try_wait().ok().flatten());
            if let Some(status) = exited {
                println!("server exited ({status}); waiting for a change");
                child = None;
            }
            let now = snapshot(&target.dir);
            if now != seen {
                // Let editors finish writing (several files, temp-then-rename) before rebuilding.
                std::thread::sleep(POLL);
                seen = snapshot(&target.dir);
                break;
            }
        }
    }
}

fn start_server(dir: &Path) -> Option<Child> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    match Command::new(cargo)
        .current_dir(dir)
        .args(["run", "--quiet", "--bin", "server"])
        .spawn()
    {
        Ok(child) => Some(child),
        Err(e) => {
            eprintln!("cargo triad: could not start the server: {e}");
            None
        }
    }
}

fn stop(child: &mut Option<Child>) {
    if let Some(mut running) = child.take() {
        let _ = running.kill();
        let _ = running.wait();
    }
}

/// Modification time of every file the gate depends on.
#[must_use]
pub fn snapshot(dir: &Path) -> BTreeMap<PathBuf, SystemTime> {
    let mut out = BTreeMap::new();
    for file in ["Cargo.toml", "Cargo.lock"] {
        record(&dir.join(file), &mut out);
    }
    for sub in ["src", "tests"] {
        walk(&dir.join(sub), &mut out, 0);
    }
    out
}

fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, SystemTime>, depth: usize) {
    if depth > 16 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let hidden = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with('.'));
        if hidden {
            continue;
        }
        if path.is_dir() {
            walk(&path, out, depth + 1);
        } else {
            record(&path, out);
        }
    }
}

fn record(path: &Path, out: &mut BTreeMap<PathBuf, SystemTime>) {
    if let Ok(modified) = std::fs::metadata(path).and_then(|m| m.modified()) {
        out.insert(path.to_path_buf(), modified);
    }
}

#[cfg(test)]
mod tests {
    use super::snapshot;

    #[test]
    fn a_snapshot_changes_when_a_source_file_changes() {
        let dir = std::env::temp_dir().join(format!("cargo-triad-dev-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src/nested")).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]").unwrap();
        std::fs::write(dir.join("src/lib.rs"), "").unwrap();
        std::fs::write(dir.join("src/.hidden.swp"), "").unwrap();
        let before = snapshot(&dir);
        assert_eq!(before.len(), 2, "{before:?}");
        std::fs::write(dir.join("src/nested/new.rs"), "").unwrap();
        let after = snapshot(&dir);
        assert_ne!(before, after);
        assert_eq!(after.len(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
