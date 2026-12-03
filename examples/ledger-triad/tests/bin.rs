//! End-to-end behaviour of the real `ledger-triad` binary: output and exit codes.

use std::process::Command;

fn triad(args: &[&str]) -> (i32, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_ledger-triad"))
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
fn usage_errors_exit_with_code_2_and_print_usage_on_stderr() {
    for args in [&["describe", "--jsno"][..], &["frobnicate"], &[]] {
        let (code, stdout, stderr) = triad(args);
        assert_eq!(code, 2, "args {args:?}");
        assert!(stdout.is_empty());
        assert!(stderr.contains("triad <command>"), "{stderr}");
    }
}
