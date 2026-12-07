//! A small [Model Context Protocol](https://modelcontextprotocol.io) server over stdio.
//!
//! `triad mcp` (or `cargo triad mcp`) lets an AI agent call `describe`, `check` and `query` as
//! tools instead of shelling out and parsing text. Each tool runs the same code as the CLI
//! command and returns its output as text, so answers match what a human sees.
//!
//! It speaks newline-delimited JSON-RPC 2.0 on stdin/stdout, synchronously and with no async
//! runtime: `initialize`, `ping`, `tools/list` and `tools/call`. Register it with a client,
//! for example in a project's `.mcp.json`:
//!
//! ```json
//! { "mcpServers": { "triad": { "command": "cargo", "args": ["triad", "mcp"] } } }
//! ```

use std::io::{BufRead, Write};

use serde_json::{Value, json};
use triad_core::App;

/// The newest protocol version this server implements. A client asking for another version
/// gets this one back, as the protocol prescribes.
pub const PROTOCOL_VERSION: &str = "2025-06-18";

/// Reads requests from `input` until it closes, writing one response line per request.
///
/// # Errors
/// I/O errors on `input` or `output`.
pub fn serve(app: &App, input: impl BufRead, mut output: impl Write) -> std::io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(response) = handle(app, &line) {
            serde_json::to_writer(&mut output, &response)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
    Ok(())
}

/// Handles one JSON-RPC message. Returns `None` for notifications, which get no response.
pub fn handle(app: &App, line: &str) -> Option<Value> {
    let request: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(error) => {
            return Some(rpc_error(
                &Value::Null,
                -32700,
                &format!("parse error: {error}"),
            ));
        }
    };
    let id = request.get("id").cloned();
    let method = request
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    // A message without an id is a notification (`notifications/initialized`, cancellations).
    let id = id?;
    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": {
                "name": format!("triad-{}", app.name()),
                "version": env!("CARGO_PKG_VERSION"),
            },
            "instructions": "Ask the triad model instead of reading the code: describe for the catalog, \
                check for the gate (scenarios, coverage, declarations), query tools for slices.",
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => call_tool(app, &params),
        other => Err((-32601, format!("method `{other}` is not supported"))),
    };
    Some(match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => rpc_error(&id, code, &message),
    })
}

fn rpc_error(id: &Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn tools() -> Value {
    let no_args = json!({ "type": "object", "properties": {}, "additionalProperties": false });
    json!([
        {
            "name": "describe",
            "description": "The model catalog as JSON: aggregates, commands (what they emit, which errors), events, errors with HTTP status and hint, invariants, scenarios. Schemas are left out unless asked for.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "aggregate": { "type": "string", "description": "Only this aggregate." },
                    "schemas": { "type": "boolean", "description": "Include JSON Schemas (large).", "default": false }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "check",
            "description": "Run every scenario and the coverage gate. Returns failing scenarios and violations, each with a hint or a stub to paste.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "strict": { "type": "boolean", "description": "Treat warnings as errors.", "default": true }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "list_aggregates",
            "description": "Compact list of aggregates with their commands and events.",
            "inputSchema": no_args
        },
        {
            "name": "uncovered_commands",
            "description": "Commands that have no scenario yet (the to-do list).",
            "inputSchema": no_args
        },
        {
            "name": "list_projections",
            "description": "Declared projections: lifecycle, storage, version, and the events they read.",
            "inputSchema": no_args
        },
        {
            "name": "list_queries",
            "description": "Declared queries: the projection they read, the route, and the parameters.",
            "inputSchema": no_args
        },
        {
            "name": "scenarios_for",
            "description": "Scenarios that exercise one command.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": { "type": "string", "description": "Aggregate.Command, e.g. Account.Withdraw (case-sensitive)." }
                },
                "required": ["target"],
                "additionalProperties": false
            }
        },
        {
            "name": "ui_for",
            "description": "The web UI slice of one command: the views that render its form, their page, POST and live routes, and the live queries its events reach (from the web crate's triad.ui.json).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": { "type": "string", "description": "Aggregate.Command, e.g. Account.Deposit (case-sensitive)." }
                },
                "required": ["target"],
                "additionalProperties": false
            }
        },
        {
            "name": "openapi",
            "description": "OpenAPI 3.1 document of the HTTP routes triad-http serves for this model.",
            "inputSchema": no_args
        },
        {
            "name": "mermaid",
            "description": "Mermaid flowchart of commands, events and errors.",
            "inputSchema": no_args
        }
    ])
}

fn call_tool(app: &App, params: &Value) -> Result<Value, (i64, String)> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or((-32602, "tools/call needs a `name`".to_owned()))?;
    let arguments = params.get("arguments").cloned().unwrap_or(json!({}));
    let text_arg = |key: &str| {
        arguments
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let bool_arg = |key: &str, default: bool| {
        arguments
            .get(key)
            .and_then(Value::as_bool)
            .unwrap_or(default)
    };
    let args: Vec<String> = match name {
        "describe" => {
            let mut args = vec!["describe".to_owned(), "--json".to_owned()];
            if !bool_arg("schemas", false) {
                args.push("--no-schemas".to_owned());
            }
            if let Some(aggregate) = text_arg("aggregate") {
                args.extend(["--aggregate".to_owned(), aggregate]);
            }
            args
        }
        "check" => {
            let mut args = vec!["check".to_owned(), "--json".to_owned()];
            if bool_arg("strict", true) {
                args.push("--strict".to_owned());
            }
            args
        }
        "list_aggregates" => vec!["query".to_owned(), "list_aggregates".to_owned()],
        "uncovered_commands" => vec!["query".to_owned(), "uncovered_commands".to_owned()],
        "list_projections" => vec!["query".to_owned(), "list_projections".to_owned()],
        "list_queries" => vec!["query".to_owned(), "list_queries".to_owned()],
        "scenarios_for" => {
            let target =
                text_arg("target").ok_or((-32602, "scenarios_for needs `target`".to_owned()))?;
            vec!["query".to_owned(), "scenarios_for".to_owned(), target]
        }
        "ui_for" => {
            let target = text_arg("target").ok_or((-32602, "ui_for needs `target`".to_owned()))?;
            vec!["query".to_owned(), "ui_for".to_owned(), target]
        }
        "openapi" => vec!["describe".to_owned(), "--openapi".to_owned()],
        "mermaid" => vec!["describe".to_owned(), "--mermaid".to_owned()],
        other => return Err((-32602, format!("unknown tool `{other}`"))),
    };
    // A failed gate (exit 1) is a normal answer, not a tool error: the text says what failed.
    Ok(match crate::execute(app, &args) {
        Ok(output) => json!({
            "content": [{ "type": "text", "text": output.stdout }],
            "isError": false,
        }),
        Err(message) => json!({
            "content": [{ "type": "text", "text": message }],
            "isError": true,
        }),
    })
}
