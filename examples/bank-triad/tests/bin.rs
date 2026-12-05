//! End-to-end behaviour of the real `bank-triad` binary: output and exit codes.

use std::process::Command;

fn triad(args: &[&str]) -> (i32, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_bank-triad"))
        .args(args)
        .output()
        .expect("binary runs");
    (
        output.status.code().expect("exit code"),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn check_strict_passes_with_exit_code_0() {
    let (code, stdout, _) = triad(&["check", "--strict"]);
    assert_eq!(code, 0, "{stdout}");
    assert!(stdout.contains("PASS"));
}

#[test]
fn describe_json_is_valid_json() {
    let (code, stdout, _) = triad(&["describe", "--json", "--no-schemas"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("valid JSON");
    assert_eq!(value["language"], "rust");
}

#[test]
fn check_against_way1_follows_the_runner_default() {
    let committed =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../bank/triad.model.json");
    let mut previous: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&committed).unwrap()).unwrap();
    previous["projections"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|projection| projection["name"] == "AccountBalance")
        .unwrap()["schema_hash"] = serde_json::json!("changed-for-the-test");
    let path = std::env::temp_dir().join(format!(
        "triad-way1-{}-{}.json",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::write(&path, previous.to_string()).unwrap();
    let against = path.to_str().unwrap();

    let off = Command::new(env!("CARGO_BIN_EXE_bank-triad"))
        .args(["check", "--against", against])
        .env_remove("TRIAD_PROJECTION_AUTO_MIGRATE")
        .output()
        .unwrap();
    let off_out = String::from_utf8_lossy(&off.stdout);
    assert!(
        off_out.contains("Way 1 is off") && off_out.contains("will not start"),
        "{off_out}"
    );
    assert!(
        off_out.contains("TRIAD_PROJECTION_AUTO_MIGRATE unset"),
        "{off_out}"
    );

    let on = Command::new(env!("CARGO_BIN_EXE_bank-triad"))
        .args(["check", "--against", against])
        .env("TRIAD_PROJECTION_AUTO_MIGRATE", "1")
        .output()
        .unwrap();
    let on_out = String::from_utf8_lossy(&on.stdout);
    assert!(on_out.contains("Way 1 will change the table"), "{on_out}");

    let forced = Command::new(env!("CARGO_BIN_EXE_bank-triad"))
        .args(["check", "--against", against, "--no-auto-migrate"])
        .env("TRIAD_PROJECTION_AUTO_MIGRATE", "1")
        .output()
        .unwrap();
    let forced_out = String::from_utf8_lossy(&forced.stdout);
    assert!(
        forced_out.contains("Way 1 is off"),
        "--no-auto-migrate overrides the env var: {forced_out}"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn usage_errors_exit_with_code_2_and_print_usage_on_stderr() {
    for args in [&["describe", "--jsno"][..], &["frobnicate"], &[]] {
        let (code, stdout, stderr) = triad(args);
        assert_eq!(code, 2, "args {args:?}");
        assert!(stdout.is_empty());
        assert!(stderr.contains("triad <command>"), "{stderr}");
    }
}
