//! CLI behaviour: strict arguments, JSON output, exit codes.

use std::path::Path;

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
fn ui_for_lists_the_forms_views_and_live_routes_of_a_command() {
    let manifest =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/bank-web/triad.ui.json");
    let manifest = manifest.to_str().unwrap();
    let out = run(&["query", "ui_for", "Account.Deposit", "--ui", manifest]).unwrap();
    assert_eq!(out.exit, 0);
    let value: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(value["emits"], serde_json::json!(["Account.Deposited"]));
    assert_eq!(value["forms"][0]["post"], "/accounts/{id}/commands/Deposit");
    assert_eq!(value["forms"][0]["page"], "/accounts/{id}");
    assert_eq!(value["forms"][0]["live"], "/accounts/{id}/live");
    assert_eq!(value["live_queries"][0]["query"], "Balance");
    assert_eq!(
        value["live_queries"][0]["live"],
        "/accounts/{id}/balance/live"
    );

    // The test runs in crates/triad-cli: no manifest under it, so the answer says how to add one.
    let out = run(&["query", "ui_for", "Account.Deposit"]).unwrap();
    let value: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    assert!(value["forms"].as_array().unwrap().is_empty());
    assert!(
        value["note"]
            .as_str()
            .unwrap()
            .contains("assert_ui_snapshot")
    );

    assert!(run(&["query", "ui_for", "Account.deposit"]).is_err());
    assert!(
        run(&[
            "query",
            "ui_for",
            "Account.Deposit",
            "--ui",
            "/no/such/file.json"
        ])
        .is_err()
    );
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

mod failing_app {
    //! A deliberately broken app, to test the exit-1 path and failure output of the CLI.
    use triad_core::prelude::*;

    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
    pub struct Broken {
        n: u32,
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    pub enum Cmd {
        Go,
        Stay,
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    pub enum Evt {
        Went,
    }
    #[derive(Debug, PartialEq, Eq, Serialize, JsonSchema)]
    pub enum Never {}
    impl std::fmt::Display for Never {
        fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match *self {}
        }
    }
    impl std::error::Error for Never {}
    impl DomainError for Never {
        fn code(&self) -> &'static str {
            match *self {}
        }
    }
    impl Aggregate for Broken {
        const NAME: &'static str = "Broken";
        type Id = String;
        type Command = Cmd;
        type Event = Evt;
        type Error = Never;
        fn initial() -> Self {
            Self::default()
        }
        fn decide(&self, _: &Cmd, _: &Ctx) -> Result<Vec<Evt>, Never> {
            Ok(vec![Evt::Went])
        }
        fn evolve(&mut self, _: &Evt) {}
        fn declaration() -> Declaration {
            // `Stay` is not declared and `Go` has no scenario.
            Declaration::new()
                .command(CommandDecl::new("Go").emits(["Went"]))
                .event(EventDecl::new("Went"))
        }
    }
    impl Spec for Broken {
        fn scenarios() -> Vec<Scenario<Self>> {
            Vec::new()
        }
    }
    pub fn app() -> App {
        App::new("broken").aggregate::<Broken>(Persistence::EventSourced)
    }
}

#[test]
fn a_failing_app_exits_1_and_names_the_problems_in_snake_case() {
    let args: Vec<String> = ["check"].iter().map(|a| (*a).to_owned()).collect();
    let out = execute(&failing_app::app(), &args).unwrap();
    assert_eq!(out.exit, 1);
    for needle in [
        "error aggregate_without_scenarios",
        "error command_without_scenario",
        "error command_not_declared",
        "stub:",
        "FAIL",
    ] {
        assert!(
            out.stdout.contains(needle),
            "missing {needle:?} in:\n{}",
            out.stdout
        );
    }
    let args: Vec<String> = ["check", "--json"]
        .iter()
        .map(|a| (*a).to_owned())
        .collect();
    let json: serde_json::Value =
        serde_json::from_str(&execute(&failing_app::app(), &args).unwrap().stdout).unwrap();
    assert_eq!(json["passed"], false);
}

#[test]
fn query_errors_name_the_known_values() {
    let err = run(&["query", "scenarios_for", "Account.withdraw"]).unwrap_err();
    assert!(err.contains("Withdraw"), "{err}");
    let err = run(&["query", "scenarios_for", "Nope.X"]).unwrap_err();
    assert!(err.contains("Account"), "{err}");
    assert!(run(&["describe", "--aggregate", "Account", "--aggregate", "Nope"]).is_err());
    let err = run(&["describe", "--aggregate", "Nope"]).unwrap_err();
    assert!(err.contains("known aggregates: Account"), "{err}");
    let err = run(&["check", "--all-results"]).unwrap_err();
    assert!(err.contains("--json"), "{err}");
    assert!(run(&["help", "extra"]).is_err());
}

#[test]
fn check_against_flags_a_removed_stored_event() {
    let committed =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/bank/triad.model.json");
    let ok = run(&["check", "--against", committed.to_str().unwrap()]).unwrap();
    assert_eq!(ok.exit, 0, "{}", ok.stdout);

    let mut previous: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&committed).unwrap()).unwrap();
    previous["aggregates"][0]["events"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "name": "Activated",
            "doc": "",
            "version": 1
        }));
    let path = std::env::temp_dir().join(format!("triad-against-{}.json", std::process::id()));
    std::fs::write(&path, serde_json::to_string_pretty(&previous).unwrap()).unwrap();
    let out = run(&["check", "--against", path.to_str().unwrap()]).unwrap();
    assert_eq!(out.exit, 1, "{}", out.stdout);
    assert!(
        out.stdout.contains("event_breaking_change") && out.stdout.contains("Activated"),
        "{}",
        out.stdout
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn describe_openapi_and_mermaid() {
    let openapi = run(&["describe", "--openapi"]).unwrap();
    let doc: serde_json::Value = serde_json::from_str(&openapi.stdout).unwrap();
    assert_eq!(doc["openapi"], "3.1.0");
    let post = &doc["paths"]["/accounts/{id}/commands"]["post"];
    assert_eq!(
        post["requestBody"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/AccountCommand"
    );
    // Every declared error status appears, with the codes in its description.
    let responses = post["responses"].as_object().unwrap();
    assert!(responses.contains_key("200"));
    assert!(responses.contains_key("409"));
    // No `$defs` references survive the move into components.
    assert!(!openapi.stdout.contains("#/$defs/"));

    let mermaid = run(&["describe", "--mermaid"]).unwrap();
    assert!(mermaid.stdout.starts_with("flowchart LR\n"));
    assert!(mermaid.stdout.contains("Account_c_Withdraw"));

    let both = run(&["describe", "--json", "--mermaid"]);
    assert!(both.unwrap_err().contains("choose one"));
}

#[test]
fn mcp_session_lists_and_calls_tools() {
    let app = bank::app();
    let input = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"uncovered_commands","arguments":{}}}"#,
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"scenarios_for","arguments":{"target":"Account.Nope"}}}"#,
        r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"check","arguments":{}}}"#,
        r#"{"jsonrpc":"2.0","id":6,"method":"resources/list"}"#,
        "not json",
    ]
    .join("\n");
    let mut output = Vec::new();
    triad_cli::mcp::serve(&app, input.as_bytes(), &mut output).unwrap();
    let responses: Vec<serde_json::Value> = String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    // The notification gets no response: 7 responses for 8 messages.
    assert_eq!(responses.len(), 7);
    assert_eq!(responses[0]["result"]["protocolVersion"], "2025-06-18");
    let tools = responses[1]["result"]["tools"].as_array().unwrap();
    assert!(tools.iter().any(|t| t["name"] == "describe"));
    assert!(tools.iter().any(|t| t["name"] == "ui_for"));
    assert_eq!(responses[2]["result"]["content"][0]["text"], "[]\n");
    assert_eq!(responses[3]["result"]["isError"], true);
    let check: serde_json::Value = serde_json::from_str(
        responses[4]["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(check["passed"], true);
    assert_eq!(responses[5]["error"]["code"], -32601);
    assert_eq!(responses[6]["error"]["code"], -32700);
}
