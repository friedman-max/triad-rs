//! End to end: scaffold a project in a temp dir (path-dependency mode, so it needs no git
//! access), then build, test and gate it through `cargo triad`.
//!
//! The generated project is compiled once per test run into a shared target dir under
//! `CARGO_TARGET_TMPDIR`, so repeated runs are fast. Set `TRIAD_E2E_OFFLINE=1` to add
//! `--offline` (the registry cache must already hold the dependencies).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// Generated projects share one target dir and all produce a binary named `triad`, so tests
/// that build one must not interleave (a later build would replace the binary under an earlier
/// test). Hold the guard for the whole test.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn read_doc(relative: &str) -> String {
    std::fs::read_to_string(repo_root().join(relative)).unwrap_or_default()
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap_or_default()
}

/// These tests need a triad-rs checkout (path-dependency mode). A crate unpacked from the
/// registry has none, so they skip there.
fn in_checkout() -> bool {
    repo_root().join("crates/triad-core/Cargo.toml").exists()
}

fn tool() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cargo-triad"));
    cmd.env("CARGO_TARGET_DIR", shared_target());
    cmd.env_remove("TRIAD_RS_PATH");
    if std::env::var_os("TRIAD_E2E_OFFLINE").is_some() {
        cmd.env("CARGO_NET_OFFLINE", "true");
    }
    cmd
}

fn shared_target() -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("generated-project-target")
}

fn fresh_dir(label: &str) -> PathBuf {
    // Outside the repository, or Cargo would treat the project as a member of this workspace.
    let dir = std::env::temp_dir().join(format!("cargo-triad-e2e-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn text(output: &Output) -> (String, String) {
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn scaffold(parent: &Path, name: &str) -> PathBuf {
    let out = tool()
        .current_dir(parent)
        .args(["triad", "new", name, "--path-to-triad"])
        .arg(repo_root())
        .output()
        .unwrap();
    let (stdout, stderr) = text(&out);
    assert!(out.status.success(), "new failed: {stdout}{stderr}");
    // Start from the workspace's resolved versions, so a new upstream release cannot break the
    // tests (or the MSRV job); Cargo drops the entries the project does not use.
    let _ = std::fs::copy(
        repo_root().join("Cargo.lock"),
        parent.join(name).join("Cargo.lock"),
    );
    parent.join(name)
}

fn triad(project: &Path, args: &[&str]) -> (i32, String, String) {
    let out = tool()
        .current_dir(project)
        .arg("triad")
        .args(args)
        .output()
        .unwrap();
    let (stdout, stderr) = text(&out);
    (out.status.code().unwrap(), stdout, stderr)
}

#[test]
fn a_new_project_builds_passes_the_gate_and_reports_failures() {
    if !in_checkout() {
        return;
    }
    let _serial = serial();
    let parent = fresh_dir("e2e");
    let project = scaffold(&parent, "my-app");
    for file in [
        "Cargo.toml",
        "src/lib.rs",
        "src/bin/triad.rs",
        "tests/spec.rs",
        "AGENTS.md",
        "CLAUDE.md",
        "README.md",
        ".gitignore",
        "deny.toml",
        "SECURITY.md",
        ".github/dependabot.yml",
        ".github/workflows/check.yml",
        ".github/workflows/supply-chain.yml",
        ".claude/skills/using-triad/SKILL.md",
        ".claude/skills/triad-cli/SKILL.md",
    ] {
        assert!(project.join(file).exists(), "missing {file}");
    }
    let manifest = std::fs::read_to_string(project.join("Cargo.toml")).unwrap();
    assert!(!manifest.contains("[workspace]"), "must be workspace-free");
    assert!(manifest.contains(r#"triad-core = { package = "triad-rs-core", path = "#));

    // Passes the strict gate, and says so with exit code 0.
    let (code, stdout, stderr) = triad(&project, &["check", "--strict"]);
    assert_eq!(
        (code, stdout.trim()),
        (0, "6 scenarios, 0 failed, PASS"),
        "{stderr}"
    );

    // describe / query run through the same binary.
    let (code, stdout, _) = triad(&project, &["describe"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("Task [state_stored]"), "{stdout}");
    let (code, stdout, _) = triad(&project, &["query", "uncovered_commands"]);
    assert_eq!((code, stdout.trim()), (0, "[]"));

    // Usage errors from the model binary keep exit code 2.
    let (code, _, stderr) = triad(&project, &["frobnicate"]);
    assert_eq!(code, 2, "{stderr}");

    // The generated project's own tests pass too (`cargo test`).
    let out = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .current_dir(&project)
        .env("CARGO_TARGET_DIR", shared_target())
        .args(["test", "--quiet"])
        .output()
        .unwrap();
    let (stdout, stderr) = text(&out);
    assert!(out.status.success(), "cargo test failed: {stdout}{stderr}");
    assert_supply_chain(&project);

    // doctor is green on a fresh project.
    let (code, stdout, _) = triad(&project, &["doctor"]);
    assert_eq!(code, 0, "{stdout}");
    assert!(
        stdout.contains("depends on triad-rs-core (path)"),
        "{stdout}"
    );
    assert!(stdout.contains("doctor: no problems"), "{stdout}");

    // A wrong expectation fails the gate with exit code 1.
    let lib = project.join("src/lib.rs");
    let source = std::fs::read_to_string(&lib).unwrap();
    std::fs::write(
        &lib,
        source.replacen(
            "created(\"Buy milk\")])\n                .then_state",
            "created(\"Buy milk \")])\n                .then_state",
            1,
        ),
    )
    .unwrap();
    let (code, stdout, _) = triad(&project, &["check"]);
    assert_eq!(code, 1, "{stdout}");
    assert!(stdout.contains("scenario_failed"), "{stdout}");

    // A compile error is reported as 101, not as a gate failure.
    std::fs::write(&lib, format!("{source}\nfn broken( {{")).unwrap();
    let (code, _, stderr) = triad(&project, &["check"]);
    assert_eq!(code, 101, "{stderr}");
    assert!(
        stderr.contains("failed; fix the compiler errors"),
        "{stderr}"
    );
}

#[test]
fn helpful_errors_outside_a_project_and_without_a_model_binary() {
    let empty = fresh_dir("empty");
    let (code, _, stderr) = triad(&empty, &["check"]);
    assert_eq!(code, 2);
    assert!(
        stderr.contains("could not read the project here"),
        "{stderr}"
    );
    assert!(stderr.contains("cargo triad new"), "{stderr}");

    // A plain crate with no triad binary.
    let plain = fresh_dir("plain");
    let out = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .current_dir(&plain)
        .args(["init", "--name", "plain", "--quiet"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let (code, _, stderr) = triad(&plain, &["check"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("no triad model binary found"), "{stderr}");
    assert!(stderr.contains("package.metadata.triad"), "{stderr}");
    let (code, stdout, _) = triad(&plain, &["doctor"]);
    assert_eq!(code, 1);
    assert!(stdout.contains("FAIL"), "{stdout}");
}

#[test]
fn new_rejects_bad_names_and_existing_directories() {
    if !in_checkout() {
        return;
    }
    let parent = fresh_dir("names");
    for (args, needle) in [
        (vec!["new", "bad name"], "not allowed"),
        (vec!["new", "triad-core"], "reserved"),
        (vec!["new"], "usage: cargo triad new"),
        (vec!["new", "ok", "--bogus"], "unknown option"),
        (vec!["new", "triad_core"], "reserved"),
        (vec!["new", "fn"], "Rust keyword"),
        (
            vec!["new", "ok", "--version", "not a version"],
            "not a cargo version",
        ),
        (
            vec!["new", "ok", "--branch", "a", "--tag", "b"],
            "at most one",
        ),
        (
            vec![
                "new",
                "ok",
                "--path-to-triad",
                "/x",
                "--git",
                "https://e.com/r",
            ],
            "cannot be combined",
        ),
    ] {
        let out = tool()
            .current_dir(&parent)
            .arg("triad")
            .args(&args)
            .output()
            .unwrap();
        let (_, stderr) = text(&out);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(stderr.contains(needle), "{args:?}: {stderr}");
    }
    std::fs::create_dir(parent.join("taken")).unwrap();
    let out = tool()
        .current_dir(&parent)
        .args(["triad", "new", "taken", "--path-to-triad"])
        .arg(repo_root())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out).1.contains("already exists"));
    let _ = std::fs::remove_dir_all(&parent);
}

#[test]
fn new_refuses_to_create_a_project_inside_a_cargo_workspace() {
    let parent = fresh_dir("in-workspace");
    std::fs::write(parent.join("Cargo.toml"), "[workspace]\nmembers = []\n").unwrap();
    let out = tool()
        .current_dir(&parent)
        .args(["triad", "new", "inner"])
        .output()
        .unwrap();
    let (_, stderr) = text(&out);
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains("inside the Cargo workspace"), "{stderr}");
    assert!(!parent.join("inner").exists());
    let _ = std::fs::remove_dir_all(&parent);
}

#[test]
fn the_default_source_is_a_pinned_crates_io_version() {
    let parent = fresh_dir("crates-io");
    let out = tool()
        .current_dir(&parent)
        .args(["triad", "new", "g"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out).1);
    let manifest = std::fs::read_to_string(parent.join("g/Cargo.toml")).unwrap();
    let pinned = format!(
        "triad-core = {{ package = \"triad-rs-core\", version = \"={}\" }}",
        env!("CARGO_PKG_VERSION")
    );
    assert!(manifest.contains(&pinned), "{manifest}");
    assert!(
        manifest.contains("schemars = \"1\""),
        "prelude derives need a direct schemars dependency: {manifest}"
    );
    assert!(!manifest.contains("git = "), "{manifest}");
}

#[test]
fn version_flag_pins_an_exact_crates_io_requirement() {
    let parent = fresh_dir("version");
    let out = tool()
        .current_dir(&parent)
        .args(["triad", "new", "pinned", "--version", "0.1.0"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out).1);
    let manifest = std::fs::read_to_string(parent.join("pinned/Cargo.toml")).unwrap();
    assert!(
        manifest.contains(r#"triad-core = { package = "triad-rs-core", version = "=0.1.0" }"#),
        "{manifest}"
    );
    assert!(
        manifest.contains(r#"triad-cli = { package = "triad-rs-cli", version = "=0.1.0" }"#),
        "{manifest}"
    );
}

#[test]
fn in_the_triad_rs_workspace_the_package_flag_picks_an_example() {
    if !in_checkout() {
        return;
    }
    let root = repo_root();
    let (code, _, stderr) = triad(&root, &["check"]);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("several triad model binaries"), "{stderr}");
    let (code, stdout, stderr) = triad(&root, &["-p", "tasks-triad", "check", "--strict"]);
    assert_eq!(
        (code, stdout.trim()),
        (0, "9 scenarios, 0 failed, PASS"),
        "{stderr}"
    );
    let (code, stdout, stderr) = triad(&root, &["check", "--workspace", "--strict"]);
    assert_eq!(code, 0, "{stderr}\n{stdout}");
    assert!(stdout.contains("== bank-triad =="), "{stdout}");
    assert!(stdout.contains("== ledger-triad =="), "{stdout}");
    assert!(stdout.contains("== tasks-triad =="), "{stdout}");
    assert!(stdout.contains("PASS"), "{stdout}");
}

#[test]
fn bundled_skills_match_the_plugin_skills() {
    let root = repo_root();
    let plugin = root.join("plugin/skills");
    if !plugin.exists() {
        return; // packaged crate: nothing to compare against
    }
    let mut names: Vec<String> = std::fs::read_dir(&plugin)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    let mut bundled: Vec<String> = cargo_triad::scaffold::SKILLS
        .iter()
        .map(|(n, _)| (*n).to_owned())
        .collect();
    bundled.sort();
    assert_eq!(
        names, bundled,
        "run scripts/sync-cargo-triad-templates.sh and update SKILLS"
    );
    for (name, body) in cargo_triad::scaffold::SKILLS {
        let original = std::fs::read_to_string(plugin.join(name).join("SKILL.md")).unwrap();
        assert_eq!(
            &original, body,
            "{name} differs: run scripts/sync-cargo-triad-templates.sh"
        );
    }
}

/// The quickstart (docs/quickstart.md, section 4) adds a `Reopen` command to the scaffolded
/// project. This replays that exact edit with the two files the docs were written from, so the
/// documented gate output (fail before the scenarios, pass after) stays true.
#[test]
fn the_quickstart_reopen_walkthrough_behaves_as_documented() {
    if !in_checkout() {
        return;
    }
    let _serial = serial();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let dir = fresh_dir("quickstart");
    let project = scaffold(&dir, "my-app");
    let lib = project.join("src/lib.rs");

    std::fs::copy(fixtures.join("reopen_without_scenarios.rs"), &lib).unwrap();
    let (code, stdout, _) = triad(&project, &["check"]);
    assert_eq!(code, 1, "{stdout}");
    assert!(
        stdout.contains("error command_without_scenario: command `Task.Reopen` has no scenario")
    );
    assert!(stdout.contains("warning event_never_emitted: event `Reopened` is declared"));
    assert!(
        stdout.ends_with("6 scenarios, 0 failed, FAIL\n"),
        "{stdout}"
    );
    // The block shown in the quickstart is this exact output.
    let quickstart = read_doc("docs/quickstart.md");
    assert!(
        quickstart.contains(&format!("$ cargo triad check\n{stdout}")),
        "docs/quickstart.md no longer shows the real failing gate output:\n{stdout}"
    );

    std::fs::copy(fixtures.join("reopen_with_scenarios.rs"), &lib).unwrap();
    let (code, stdout, _) = triad(&project, &["check", "--strict"]);
    assert_eq!(code, 0, "{stdout}");
    assert_eq!(stdout, "9 scenarios, 0 failed, PASS\n");
    let (_, stdout, _) = triad(&project, &["describe"]);
    assert!(
        quickstart.contains(&format!(
            "$ cargo triad check --strict\n9 scenarios, 0 failed, PASS\n```\n\n```text\n$ cargo triad describe\n{stdout}"
        )),
        "docs/quickstart.md no longer shows the real passing output:\n{stdout}"
    );
    assert_eq!(
        stdout,
        "my-app (fnv1a64:4ac2cab8951f82c4)\n\
         - Task [state_stored]: A to-do task that can be completed.\n    \
         commands: Create, Complete, Reopen\n    \
         events:   Created, Completed, Reopened\n\
         scenario coverage: 3/3\n"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The discovery guide (docs/discovery.md) takes the `toolshed` idea from nothing to a first
/// model in three gate runs. This replays them with the files the guide was written from.
#[test]
fn the_discovery_worked_example_behaves_as_documented() {
    if !in_checkout() {
        return;
    }
    let _serial = serial();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let dir = fresh_dir("discovery");
    let project = scaffold(&dir, "toolshed");
    let lib = project.join("src/lib.rs");
    let stage = |name: &str| {
        std::fs::copy(fixtures.join(name), &lib).unwrap();
    };

    stage("toolshed_0_no_scenarios.rs");
    let (code, stdout, _) = triad(&project, &["check"]);
    assert_eq!(code, 1, "{stdout}");
    assert!(
        stdout.starts_with("error aggregate_without_scenarios: aggregate `Tool` has no scenarios")
    );
    assert!(
        stdout.ends_with("0 scenarios, 0 failed, FAIL\n"),
        "{stdout}"
    );
    let guide = read_doc("docs/discovery.md");
    let shown = guide
        .split("$ cargo triad check\n")
        .nth(1)
        .and_then(|rest| rest.split("```").next())
        .unwrap_or_default();
    assert!(
        shown.starts_with("error aggregate_without_scenarios"),
        "{shown}"
    );
    for line in shown.lines().filter(|l| *l != "...") {
        assert!(
            stdout.lines().any(|real| real == line),
            "docs/discovery.md shows a line the gate does not print: {line}"
        );
    }

    stage("toolshed_1_happy_paths.rs");
    let (code, stdout, _) = triad(&project, &["check"]);
    assert_eq!(code, 0, "lenient mode passes with warnings: {stdout}");
    let (code, stdout, _) = triad(&project, &["check", "--strict"]);
    assert_eq!(code, 1, "{stdout}");
    assert_eq!(
        stdout.matches("warning error_never_exercised").count(),
        6,
        "{stdout}"
    );
    assert!(
        stdout.ends_with("3 scenarios, 0 failed, FAIL\n"),
        "{stdout}"
    );
    assert!(
        guide.contains(&format!("$ cargo triad check --strict\n{stdout}")),
        "docs/discovery.md no longer shows the real stage-1 output:\n{stdout}"
    );

    stage("toolshed_2_all.rs");
    let (code, stdout, _) = triad(&project, &["check", "--strict"]);
    assert_eq!(code, 0, "{stdout}");
    assert_eq!(stdout, "11 scenarios, 0 failed, PASS\n");
    let (_, stdout, _) = triad(&project, &["describe"]);
    assert!(
        guide.contains(&format!(
            "$ cargo triad check --strict\n11 scenarios, 0 failed, PASS\n$ cargo triad describe\n{stdout}"
        )),
        "docs/discovery.md no longer shows the real final output:\n{stdout}"
    );
    assert_eq!(
        stdout,
        "toolshed (fnv1a64:8ccff5edb00cc9b4)\n\
         - Tool [event_sourced]: A tool the library owns: on the shelf or on loan to exactly one member.\n    \
         commands: Register, CheckOut, Return\n    \
         events:   Registered, CheckedOut, Returned\n\
         scenario coverage: 3/3\n"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_build_failure_that_is_not_a_compile_error_is_a_setup_error() {
    // The dependencies cannot be fetched (the repository does not exist): that is not "the
    // project did not compile" (101), so agents must not start editing code.
    let parent = fresh_dir("unreachable");
    let missing = parent.join("no-such-repo");
    let out = tool()
        .current_dir(&parent)
        .args(["triad", "new", "app", "--git"])
        .arg(format!("file://{}", missing.display()))
        .output()
        .unwrap();
    assert!(out.status.success(), "{:?}", text(&out));
    let (code, _, stderr) = triad(&parent.join("app"), &["check"]);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("reported no compiler error"), "{stderr}");
    let _ = std::fs::remove_dir_all(&parent);
}

#[test]
fn add_aggregate_writes_a_module_that_passes_the_gate() {
    if !in_checkout() {
        return;
    }
    let _serial = serial();
    let parent = fresh_dir("add");
    let project = scaffold(&parent, "my-shop");
    let (code, stdout, stderr) = triad(&project, &["add", "aggregate", "LineItem"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(project.join("src/line_item.rs").exists());
    let lib = std::fs::read_to_string(project.join("src/lib.rs")).unwrap();
    assert!(lib.contains("pub mod line_item;"), "{lib}");
    assert!(
        lib.contains(".aggregate::<line_item::LineItem>(Persistence::EventSourced)"),
        "{lib}"
    );

    // 6 Task scenarios plus 3 generated ones, all passing, every command covered.
    let (code, stdout, stderr) = triad(&project, &["check", "--strict"]);
    assert_eq!(
        (code, stdout.trim()),
        (0, "9 scenarios, 0 failed, PASS"),
        "{stderr}"
    );
    let (_, stdout, _) = triad(&project, &["describe"]);
    assert!(stdout.contains("LineItem [event_sourced]"), "{stdout}");
    let (_, stdout, _) = triad(&project, &["describe", "--json", "--no-schemas"]);
    assert!(stdout.contains("\"line_item.already_exists\""), "{stdout}");

    // Adding it again, or a bad name, is refused without touching anything.
    let (code, _, stderr) = triad(&project, &["add", "aggregate", "LineItem"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("already exists"), "{stderr}");
    let (code, _, stderr) = triad(&project, &["add", "aggregate", "line_item"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("UpperCamelCase"), "{stderr}");
    assert_eq!(
        std::fs::read_to_string(project.join("src/lib.rs")).unwrap(),
        lib
    );

    // add event, then add command reusing it: it builds, and the gate names the TODO scenario.
    let (code, stdout, stderr) = triad(&project, &["add", "event", "LineItem", "Archived"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    let (code, stdout, stderr) = triad(
        &project,
        &[
            "add", "command", "LineItem", "Archive", "--emits", "Archived",
        ],
    );
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("TODO scenario"), "{stdout}");
    let (code, stdout, stderr) = triad(&project, &["check"]);
    assert_eq!(code, 1, "{stdout}{stderr}");
    assert!(stdout.contains("TODO Archive"), "{stdout}");
    let module = project.join("src/line_item.rs");
    let source = std::fs::read_to_string(&module).unwrap();
    std::fs::write(
        &module,
        source.replace("TODO Archive: describe the behaviour", "Archive a LineItem"),
    )
    .unwrap();
    let (code, stdout, stderr) = triad(&project, &["check", "--strict"]);
    assert_eq!(
        (code, stdout.trim()),
        (0, "10 scenarios, 0 failed, PASS"),
        "{stderr}"
    );
    let (_, stdout, _) = triad(&project, &["query", "scenarios_for", "LineItem.Archive"]);
    assert!(stdout.contains("Archive a LineItem"), "{stdout}");

    // A taken name is refused; the scaffold's Task is not in the generated layout, so the
    // snippets are printed and nothing changes.
    let (code, _, stderr) = triad(
        &project,
        &[
            "add", "command", "LineItem", "Archive", "--emits", "Archived",
        ],
    );
    assert_eq!(code, 2);
    assert!(stderr.contains("exists already"), "{stderr}");
    let (code, stdout, stderr) = triad(
        &project,
        &["add", "command", "Task", "Reopen", "--emits", "Reopened"],
    );
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("nothing was changed"), "{stdout}");
    assert!(stdout.contains("TaskCommand::Reopen => {"), "{stdout}");
    assert_eq!(
        std::fs::read_to_string(project.join("src/lib.rs")).unwrap(),
        lib
    );
}

#[test]
fn new_with_postgres_adds_a_server_that_builds() {
    if !in_checkout() {
        return;
    }
    let _serial = serial();
    let parent = fresh_dir("with");
    let out = tool()
        .current_dir(&parent)
        .args([
            "triad",
            "new",
            "my-api",
            "--with",
            "http,postgres",
            "--path-to-triad",
        ])
        .arg(repo_root())
        .output()
        .unwrap();
    let (stdout, stderr) = text(&out);
    assert!(out.status.success(), "{stdout}{stderr}");
    assert!(stdout.contains("cargo run --bin server"), "{stdout}");
    let project = parent.join("my-api");
    let _ = std::fs::copy(repo_root().join("Cargo.lock"), project.join("Cargo.lock"));
    let manifest = std::fs::read_to_string(project.join("Cargo.toml")).unwrap();
    for dep in [
        "triad-http",
        "triad-runtime",
        "triad-store-postgres",
        "tokio",
        "axum",
    ] {
        assert!(
            manifest.contains(&format!("\n{dep} = ")),
            "{dep}: {manifest}"
        );
    }
    let server = std::fs::read_to_string(project.join("src/bin/server.rs")).unwrap();
    assert!(server.contains("PostgresStore") && server.contains("my_api::app()"));

    let mut cargo = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo
        .current_dir(&project)
        .env("CARGO_TARGET_DIR", shared_target())
        .args(["build", "--quiet", "--bin", "server"]);
    if std::env::var_os("TRIAD_E2E_OFFLINE").is_some() {
        cargo.arg("--offline");
    }
    let built = cargo.output().unwrap();
    let (stdout, stderr) = text(&built);
    assert!(built.status.success(), "{stdout}{stderr}");
    assert_supply_chain(&project);
    // The gate is unaffected by the extra binary.
    let (code, stdout, stderr) = triad(&project, &["check", "--strict"]);
    assert_eq!(
        (code, stdout.trim()),
        (0, "6 scenarios, 0 failed, PASS"),
        "{stderr}"
    );
}

#[test]
fn new_with_web_adds_a_web_app_whose_form_check_passes() {
    if !in_checkout() {
        return;
    }
    let _serial = serial();
    let parent = fresh_dir("web");
    let out = tool()
        .current_dir(&parent)
        .args(["triad", "new", "my-web", "--with", "web", "--path-to-triad"])
        .arg(repo_root())
        .output()
        .unwrap();
    let (stdout, stderr) = text(&out);
    assert!(out.status.success(), "{stdout}{stderr}");
    assert!(stdout.contains("cargo run --bin web"), "{stdout}");
    let project = parent.join("my-web");
    let _ = std::fs::copy(repo_root().join("Cargo.lock"), project.join("Cargo.lock"));
    let manifest = std::fs::read_to_string(project.join("Cargo.toml")).unwrap();
    for dep in [
        "triad-web",
        "triad-runtime",
        "triad-http",
        "maud",
        "tokio",
        "axum",
    ] {
        assert!(
            manifest.contains(&format!("\n{dep} = ")),
            "{dep}: {manifest}"
        );
    }
    for file in [
        "src/bin/web/main.rs",
        "src/bin/web/features/tasks/mod.rs",
        "src/bin/web/features/tasks/views.rs",
    ] {
        assert!(project.join(file).exists(), "{file}");
    }

    // `cargo test --bin web` runs the form check: every form matches the model.
    let mut cargo = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo
        .current_dir(&project)
        .env("CARGO_TARGET_DIR", shared_target())
        .args(["test", "--quiet", "--bin", "web"]);
    if std::env::var_os("TRIAD_E2E_OFFLINE").is_some() {
        cargo.arg("--offline");
    }
    let tested = cargo.output().unwrap();
    let (stdout, stderr) = text(&tested);
    assert!(tested.status.success(), "{stdout}{stderr}");
    assert!(stdout.contains("2 passed"), "{stdout}");
    assert_supply_chain(&project);

    // The second test wrote triad.ui.json; `query ui_for` reads it.
    assert!(project.join("triad.ui.json").exists());
    let (code, stdout, stderr) = triad(&project, &["query", "ui_for", "Task.Create"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    let slice: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(
        slice["forms"][0]["post"], "/tasks/{id}/commands/Create",
        "{stdout}"
    );

    let (code, stdout, _) = triad(&project, &["doctor"]);
    assert_eq!(code, 0, "{stdout}");
    assert!(
        stdout.contains("web: a test calls assert_forms"),
        "{stdout}"
    );
    assert!(
        stdout.contains("web: HTTP/2 is enabled on triad-rs-web"),
        "{stdout}"
    );
    assert!(
        stdout.contains("web: Datastar bundle matches DATASTAR_SHA256"),
        "{stdout}"
    );
}

/// The files `cargo triad new` writes for the supply-chain check, and the quick
/// `cargo deny` command once the project has been built (so `Cargo.lock` matches).
/// Skips the command when `cargo-deny` is not installed. The `check` CI job installs it.
fn assert_supply_chain(project: &Path) {
    let security = std::fs::read_to_string(project.join("SECURITY.md")).unwrap();
    assert!(
        security.contains("OWNER/REPO"),
        "SECURITY.md should leave a repository placeholder: {security}"
    );
    assert!(
        !security.contains('@'),
        "SECURITY.md must not contain an email address"
    );
    let bin = std::env::var_os("CARGO_DENY").unwrap_or_else(|| "cargo-deny".into());
    let version = Command::new(&bin).arg("--version").output();
    if version
        .as_ref()
        .map(|o| o.status.success())
        .unwrap_or(false)
    {
        let out = Command::new(&bin)
            .current_dir(project)
            .args(["--locked", "check", "bans", "licenses", "sources"])
            .output()
            .unwrap();
        let (stdout, stderr) = text(&out);
        assert!(
            out.status.success(),
            "cargo deny --locked check bans licenses sources failed:\n{stdout}{stderr}"
        );
    } else {
        eprintln!("skipped cargo deny check (cargo-deny not installed)");
    }
}
