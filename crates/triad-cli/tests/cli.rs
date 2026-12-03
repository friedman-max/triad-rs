//! CLI behaviour: strict arguments, JSON output, exit codes.

use triad_cli::execute;

fn run(args: &[&str]) -> Result<triad_cli::Output, String> {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    execute(&bank::app(), &args)
}

#[test]
fn describe_json_is_valid_json_with_a_hash() {
    let out = run(&["describe", "--json", "--no-schemas"]).unwrap();
    let value: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(value["catalog_version"], 1);
    assert!(
        value["model_hash"]
            .as_str()
            .unwrap()
            .starts_with("fnv1a64:")
    );
    assert!(value["aggregates"][0].get("schemas").is_none());
    // The CLI output must load back into the library type (older/leaner files stay readable).
    let catalog: triad_core::Catalog = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(catalog.model_hash, bank::app().catalog().model_hash);
}

#[test]
fn describe_aggregate_slices_and_unknown_aggregate_is_an_error() {
    let out = run(&["describe", "--json", "--aggregate", "Account"]).unwrap();
    assert_eq!(out.exit, 0);
    assert!(run(&["describe", "--aggregate", "Nope"]).is_err());
}

#[test]
fn check_passes_for_the_bank_example() {
    let out = run(&["check", "--json", "--strict"]).unwrap();
    assert_eq!(out.exit, 0, "{}", out.stdout);
    // Passing scenarios carry no failure context, so the output stays small.
    assert!(!out.stdout.contains("\"context\""));
}

#[test]
fn queries_answer_as_json() {
    let out = run(&["query", "scenarios_for", "Account.Withdraw"]).unwrap();
    let value: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(value.as_array().unwrap().len(), 5);
    let out = run(&["query", "uncovered_commands"]).unwrap();
    assert_eq!(out.stdout.trim(), "[]");
}

#[test]
fn mistyped_input_is_a_usage_error_not_silently_ignored() {
    assert!(run(&[]).is_err());
    assert!(run(&["describe", "--jsno"]).is_err());
    assert!(run(&["describe", "--aggregate"]).is_err());
    assert!(run(&["describe", "extra"]).is_err());
    assert!(run(&["query", "scenarios_for"]).is_err());
    assert!(run(&["query", "nope"]).is_err());
    assert!(run(&["frobnicate"]).is_err());
}
