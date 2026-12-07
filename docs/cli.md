# CLI reference

**Works today in this repository.** The `$ ` blocks on this page are this checkout's `cargo-triad` 0.2.0, re-run by `scripts/check-docs.sh`. They are not what `cargo install cargo-triad` prints. That install is 0.1.0. The quickstart that builds from crates.io is [quickstart.md](quickstart.md#1-install-and-create-a-project).

**Unreleased (0.2.0)** — absent from the crates.io 0.1.0 tool and, where noted, from the 0.1.0 libraries:

| Command | Where it lives | On a 0.1.0-pinned project |
|---|---|---|
| `new`, `doctor`, `describe`, `check`, `query` | 0.1.0 and this tree | works, after the [quickstart](quickstart.md#1-install-and-create-a-project) dependency edit |
| `new --version`, `new --with`, `add`, `dev`, `--workspace` | this tree's `cargo-triad` only | `add` writes a file, then the build fails (no `Variants` derive). The others are unknown or scaffold 0.2.0-only code |
| `describe --openapi`, `describe --mermaid`, `check --against`, `mcp` | this tree's `triad-rs-cli` only | unknown flag or unknown command |

Use them with both the tool and the libraries from git, as in [unreleased.md](unreleased.md). `cargo install --git https://github.com/justhamade/triad-rs cargo-triad` installs the `cargo-triad` on `main`. The repository is private, so the fetch needs read access.

```sh
cargo install cargo-triad        # 0.1.0 today; see the quickstart before you run new
cargo triad new my-app           # this page's checked output is the 0.2.0 binary
cd my-app && cargo triad check
```

`cargo triad` is a Cargo [external subcommand](https://doc.rust-lang.org/cargo/reference/external-tools.html#custom-subcommands) (the `cargo-triad` binary):

| Command | What it does |
|---|---|
| `cargo triad new NAME [--with http[,postgres][,web]] [source options]` | scaffold a standalone project with a sample aggregate, six scenarios, the model binary, `AGENTS.md`, `CLAUDE.md`, the agent skills, and a supply-chain check (`deny.toml`, `SECURITY.md`, Dependabot, GitHub Actions); `--with http` adds an HTTP server, `--with web` a server-rendered UI ([web.md](web.md)) |
| `cargo triad add aggregate NAME [--state-stored]` | write `src/<name>.rs`, an aggregate that passes the gate, and register it ([below](#cargo-triad-add-aggregate)) |
| `cargo triad add command AGG NAME --emits EVENT` / `add event AGG NAME` | add a command (variant, `decide` arm, declaration, TODO scenario) or an event (variant, `evolve` arm) to an aggregate ([below](#cargo-triad-add-command-and-add-event)) |
| `cargo triad [-p PKG] add component NAME` | write `src/components/<name>.rs` in the web app, with gallery examples and a snapshot test ([below](#cargo-triad-add-component)) |
| `cargo triad dev [--no-server] [--strict]` | rerun the gate on every change and restart the web app or the server ([below](#cargo-triad-dev)) |
| `cargo triad doctor [--build]` | check the toolchain and the project wiring (exit 1 on a failure) |
| `cargo triad [-p PKG] describe\|check\|query\|mcp ...` | build and run the project's model binary and pass its exit code through |

When the project depends on `triad-rs-web`, `doctor` also checks that `maud` is a dependency and that a test calls `assert_forms`. A path dependency is checked for axum's `http2` feature and for the vendored Datastar file matching `DATASTAR_SHA256`. A crates.io dependency leaves those two checks to that crate's own tests.

`--with web` adds `src/bin/web/` (one feature folder, the form check and the UI manifest tests):

<!-- check-cwd: @tmp -->
```console
$ cargo triad new my-web --with web
Created `my-web` in ./my-web (27 files; triad-core and triad-cli from crates.io =0.2.0).

Next:
  cd my-web
  cargo triad check
  cargo triad describe
  cargo run --bin web      # then open http://127.0.0.1:3000/tasks/new
  cargo test               # includes the form check
```

In that project (here with a path dependency on this checkout), `doctor` adds the web lines:

<!-- check-cwd: @my-web -->
```console
$ cargo triad doctor | grep 'web:'
ok    web: depends on triad-rs-web and maud
ok    web: a test calls assert_forms
ok    web: HTTP/2 is enabled on triad-rs-web
ok    web: Datastar bundle matches DATASTAR_SHA256
```

The model binary is the app's own tiny `triad` binary. It is the thing that knows your model, and it is two lines of code:

```rust
fn main() -> std::process::ExitCode {
    triad_cli::run(bank::app(), std::env::args().skip(1))
}
```

`cargo triad` finds it in this order: `[package.metadata.triad] bin = "..."` in the manifest, then a bin named `triad`, then the only bin of a package named `*-triad` that depends on `triad-cli`. In a workspace with several apps (this repository's `examples/`), choose one with `-p`: `cargo triad -p bank-triad check`. `--manifest-path PATH` also works. Without `cargo-triad` installed you can still run the binary directly: `cargo run -q -p bank-triad -- check`.

The output blocks on this page are **checked in CI**. `scripts/check-docs.sh` re-runs each `$ ` command (with the `cargo-triad` built from the checkout) and fails if the output differs. To refresh them after a model change, run `python3 scripts/check_docs.py --update-cli` and review the diff.

## `cargo triad new`

```console
$ cargo triad new --help
cargo triad new: create a standalone triad-rs project

USAGE
  cargo triad new <name> [--with http[,postgres][,web]] [source options]

NAME is a lowercase Rust package name (letters, digits, `-` or `_`, starting with a letter).
It is created as ./<name>; an existing directory is never overwritten.

  --with http                add src/bin/server.rs: the HTTP routes, /openapi.json and the dev
                             dashboard at /_triad over an in-memory store (`cargo run --bin server`)
  --with postgres            the same server, on Postgres when DATABASE_URL is set (implies http)
  --with web                 add src/bin/web/: a server-rendered UI where forms are commands and
                             pages update live (`cargo run --bin web`, then http://127.0.0.1:3000)

Source options: where the new project gets the framework crates (`triad-rs-core` as `triad-core`, `triad-rs-cli` as `triad-cli`):
  (default)                  crates.io, pinned to this cargo-triad's version (`=X.Y.Z`)
  --version VERSION          crates.io requirement; a bare `X.Y.Z` is pinned as `=X.Y.Z`
  --git URL                  git dependency (default URL: https://github.com/justhamade/triad-rs)
  --branch B | --tag T | --rev SHA
                             pin that git dependency
```

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Success (`check`: the gate passed) |
| 1 | `check` ran and the gate failed |
| 2 | Usage error: unknown command, flag or name. The message and the usage text go to stderr. For `cargo triad` itself, also: no Cargo project here, no model binary found, or a build failure that is not a compile error (for example a failed dependency fetch) |
| 101 | `cargo triad` only: the project did not compile (rustc printed errors) |

Arguments are parsed **strictly**. Unknown flags, missing values and extra arguments are errors (exit 2), because agents mistype flags and should hear about it.

## `help`

```console
$ cargo triad --help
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
The model binary is `[package.metadata.triad] bin = ".."`, else a bin named `triad`, else the
only bin of a package named `*-triad`. In a workspace with several, pick one with `-p PKG`
or run every one with `--workspace`.
```

The model binary's own usage text (printed on a usage error) lists `describe`, `check` and `query` with all flags; the sections below cover them.

## `describe`: the model

```text
describe [--json] [--aggregate NAME] [--no-schemas] [--no-locations]
```

The human summary:

```console
$ cargo triad -p bank-triad describe
bank (fnv1a64:fa5b5dfeb81ebd38)
- Account [event_sourced]: A customer's bank account. The balance may go negative down to the overdraft limit.
    commands: Open, Deposit, Withdraw
    events:   Opened, Deposited, Withdrawn
scenario coverage: 3/3
projections:
- AccountBalance [background, document, v1]: One row per account: owner, balance and overdraft limit.
    reads: Account.Opened, Account.Deposited, Account.Withdrawn
queries:
- Balance /accounts/{id}/balance reads AccountBalance live
```

`--json` prints the full catalog. JSON Schemas make up most of its size: the bank catalog is about 23 KB with schemas and 14 KB with `--no-schemas`.

- `--aggregate NAME` keeps one aggregate.
- `--no-locations` drops `registered_at` and scenario `source` paths. This is the form committed as `triad.model.json`.

```console
$ cargo triad -p bank-triad describe --json --no-schemas --aggregate Account | head -20
{
  "catalog_version": 1,
  "generator": "triad-rs 0.2.0",
  "language": "rust",
  "app": "bank",
  "model_hash": "fnv1a64:fa5b5dfeb81ebd38",
  "aggregates": [
    {
      "name": "Account",
      "doc": "A customer's bank account. The balance may go negative down to the overdraft limit.",
      "persistence": "event_sourced",
      "registered_at": "examples/bank/src/lib.rs:25",
      "rust_types": {
        "state": "bank::account::Account",
        "command": "bank::commands::AccountCommand",
        "event": "bank::events::AccountEvent",
        "error": "bank::account::AccountError"
      },
      "commands": [
        {
```

Names are case-sensitive. A wrong name lists the valid ones:

```console
$ cargo triad -p bank-triad describe --aggregate Acount; echo "exit $?"
error: unknown aggregate `Acount`; known aggregates: Account

triad <command>

  describe [--json] [--aggregate NAME] [--no-schemas] [--no-locations]
                                   print the model catalog (schemas dominate its size;
                                   --no-locations gives the committable form)
  describe --openapi               OpenAPI 3.1 document of the triad-http routes (JSON)
  describe --mermaid               Mermaid flowchart: commands, events, errors
  test [--json] [--strict] [--all-results]
                                   run every scenario, including block behaviors
                                   (same gate as check; command routes are checked
                                   against the status their rejection declares)
  check [--json] [--strict] [--all-results] [--against FILE] [--no-auto-migrate]
                                   run scenarios + coverage gate (exit 1 on failure);
                                   --against compares stored events to a committed catalog
                                   (triad.model.json) and fails on a breaking change;
                                   a changed projection row warns, and says way 1 or way 2;
                                   way 1 is off unless TRIAD_PROJECTION_AUTO_MIGRATE=1 (the
                                   runner's default); --no-auto-migrate forces it off and
                                   includes the SQL way 1 would run;
                                   --json lists only failing scenarios unless --all-results
  query list_aggregates            compact aggregate list (JSON)
  query list_projections           declared projections (JSON)
  query list_queries               declared queries (JSON)
  query scenarios_for AGG.COMMAND  scenarios exercising a command (JSON)
  query uncovered_commands         commands with no scenario (JSON)
  query ui_for AGG.COMMAND [--ui FILE]
                                   the forms, views and live routes that use a command,
                                   from the web crate's triad.ui.json (found under the
                                   current directory, or FILE), plus the live queries
                                   its events reach (JSON)
  mcp                              serve describe/check/query to an AI agent over MCP (stdio)

exit 2
```

`ui_for AGG.COMMAND` is the web slice of a command, next to its rule and scenarios: each view that renders the command's form, with the page, the `POST` and the live route, and each live query whose projection reads an event the command may emit. The model binary does not link the web crate, so a test there writes `triad.ui.json` with `triad_web::assert_ui_snapshot(&web.ui_manifest(), path)` (a `cargo triad new --with web` project has that test; `TRIAD_UPDATE=1` regenerates it). `ui_for` reads every `triad.ui.json` under the current directory whose `app` is this app, or the file `--ui` names. Without one, `forms` is empty and `note` says how to add it.

```console
$ cargo triad -p bank-triad query ui_for Account.Deposit
{
  "command": "Account.Deposit",
  "emits": [
    "Account.Deposited"
  ],
  "forms": [
    {
      "aggregate": "Account",
      "live": "/accounts/{id}/live",
      "page": "/accounts/{id}",
      "post": "/accounts/{id}/commands/Deposit",
      "view": ""
    }
  ],
  "live_queries": [
    {
      "live": "/accounts/{id}/balance/live",
      "projection": "AccountBalance",
      "query": "Balance"
    }
  ],
  "manifests": [
    "examples/bank-web/triad.ui.json"
  ]
}
```

## `check`: scenarios and the coverage gate

```text
check [--json] [--strict] [--all-results]
```

```console
$ cargo triad -p bank-triad check --strict
16 scenarios, 0 failed, PASS
```

Modes:

- **Lenient** (the default for the CLI): only errors fail. Warnings are printed.
- **`--strict`**: warnings fail too. These are declared errors or events that no scenario exercises. `assert_passes` in tests is strict.
- **`--json`**: a report with `passed`, `violations` (each with `kind`, `severity`, `aggregate`, `command`, `scenario`, `source`, `message` and, when there is one, a `stub`) and `measured` coverage. By default it lists only **failing** scenario results; add `--all-results` to get every one.
- **`--against FILE`**: also compare stored events with a committed catalog (`triad.model.json`). A removed or renamed event, or a new required field, is `event_breaking_change` unless the event's version moved and an upcaster covers the old version, or the new field is optional (`#[serde(default)]`).
- **`--workspace`** (on `cargo triad`, before the command): run the command for every model binary. Use it when one service has several apps. It cannot be combined with `-p`.

```console
$ cargo triad -p bank-triad check --json | head -12
{
  "model_hash": "fnv1a64:fa5b5dfeb81ebd38",
  "passed": true,
  "scenarios_run": 16,
  "scenarios_failed": 0,
  "violations": [],
  "measured": {
    "commands_executed": [
      "Account.Deposit",
      "Account.Open",
      "Account.Withdraw"
    ],
```

A failing gate, from [step 5 of the tutorial](tutorial.md#step-5--register-it-add-a-triad-binary-run-the-gate), prints one line per violation and a stub to paste:

```text
error command_without_scenario: command `Task.Complete` has no scenario; add one to `Spec::scenarios()` for `Task` (stub attached)
  stub:
    Self::scenario("TODO Complete: describe the behaviour")
        .given([/* events */])
        .when(TaskCommand::Complete)
        .then_events([/* events */])
...
0 scenarios, 0 failed, FAIL
```

The violation `kind`s are a closed, published set, all snake_case:

| Kind | Meaning |
|---|---|
| `registration_error` | Registry problem, such as the same aggregate twice |
| `scenario_failed` | A scenario's expectation did not hold |
| `command_without_scenario` | A declared command has no scenario (stub attached) |
| `command_not_declared` | An enum variant is missing from `declaration()` (stub attached) |
| `event_not_declared` | An enum variant is missing from `declaration()` (stub attached) |
| `declared_without_variant` | The declaration names a variant that does not exist |
| `unsupported_representation` | Not an externally tagged serde enum |
| `dangling_reference` | `emits`/`errors` names something undeclared |
| `invalid_error_code` | Not `area.snake_case` |
| `duplicate_error_code` | Declared twice, or by two aggregates |
| `duplicate_scenario_name` | Two scenarios of one aggregate share a name |
| `error_never_exercised` | Warning: no scenario returns this error |
| `event_never_emitted` | Warning: no scenario emits this event |
| `no_aggregates` | `app()` registers nothing |
| `aggregate_without_scenarios` | An aggregate has no scenarios |
| `duplicate_declaration` | The same command or event is declared twice |
| `invalid_name` | Not PascalCase |
| `reserved_error_code` | Uses the `triad.` namespace |
| `error_declaration_mismatch` | The error enum and the declared codes differ in count |
| `todo_scenario_name` | A stub name (`TODO…`) was left in |
| `command_error_never_exercised` | Warning: a command's declared error is never returned by **its** scenarios |
| `command_emit_never_observed` | Warning: a command's declared event is never emitted by **its** scenarios |
| `spec_panicked` | `declaration`/`scenarios`/`invariants`/a schema panicked |
| `event_breaking_change` | A stored event or opted-in state schema would not load. Reported by `check --against` |
| `projection_without_scenario` | A projection has no scenario |
| `projection_event_never_seen` | Warning: a projection reads an event that no scenario gives |
| `projection_row_changed` | Warning from `check --against`: the row type changed. The message says way 1 or way 2, and which switch decided (the env var is unset, it is not on, or `--no-auto-migrate`). Way 1 is off unless `TRIAD_PROJECTION_AUTO_MIGRATE=1`, matching the runner. When way 1 is off the message includes the SQL |
| `query_without_scenario` | A query has no scenario |
| `query_not_executable` | A query does not read a registered projection, or its route placeholder has no parameter |
| `duplicate_query` | Two queries share a name |

## `query`: small answers for agents

```console
$ cargo triad -p bank-triad query list_aggregates
[
  {
    "name": "Account",
    "doc": "A customer's bank account. The balance may go negative down to the overdraft limit.",
    "persistence": "event_sourced",
    "commands": [
      "Open",
      "Deposit",
      "Withdraw"
    ],
    "events": [
      "Opened",
      "Deposited",
      "Withdrawn"
    ]
  }
]
```

```console
$ cargo triad -p bank-triad query uncovered_commands
[]
```

`scenarios_for AGG.COMMAND` returns every scenario that runs the command. Each one includes `given`, each step's `when` and `ctx`, and the expected outcomes. That is enough to imitate the style when you add one:

```console
$ cargo triad -p bank-triad query scenarios_for Account.Open | head -30
[
  {
    "name": "Open a new account",
    "source": "examples/bank/src/commands.rs:93",
    "kind": "command",
    "given": [],
    "steps": [
      {
        "command": "Open",
        "when": {
          "Open": {
            "overdraft_limit_cents": 100,
            "owner": "alice"
          }
        },
        "then": [
          {
            "phrases": [
              "command emits Opened",
              "event has owner \"alice\"",
              "event has overdraft_limit_cents 100",
              "state has status \"Open\"",
              "state has balance_cents 0",
              "state has overdraft_limit_cents 100",
              "response status is 200"
            ]
          }
        ]
      }
    ]
```

```console
$ cargo triad -p bank-triad query scenarios_for Account.deposit; echo "exit $?"
error: unknown command `deposit` on `Account` (known: Open, Deposit, Withdraw; names are case-sensitive)

triad <command>

  describe [--json] [--aggregate NAME] [--no-schemas] [--no-locations]
                                   print the model catalog (schemas dominate its size;
                                   --no-locations gives the committable form)
  describe --openapi               OpenAPI 3.1 document of the triad-http routes (JSON)
  describe --mermaid               Mermaid flowchart: commands, events, errors
  test [--json] [--strict] [--all-results]
                                   run every scenario, including block behaviors
                                   (same gate as check; command routes are checked
                                   against the status their rejection declares)
  check [--json] [--strict] [--all-results] [--against FILE] [--no-auto-migrate]
                                   run scenarios + coverage gate (exit 1 on failure);
                                   --against compares stored events to a committed catalog
                                   (triad.model.json) and fails on a breaking change;
                                   a changed projection row warns, and says way 1 or way 2;
                                   way 1 is off unless TRIAD_PROJECTION_AUTO_MIGRATE=1 (the
                                   runner's default); --no-auto-migrate forces it off and
                                   includes the SQL way 1 would run;
                                   --json lists only failing scenarios unless --all-results
  query list_aggregates            compact aggregate list (JSON)
  query list_projections           declared projections (JSON)
  query list_queries               declared queries (JSON)
  query scenarios_for AGG.COMMAND  scenarios exercising a command (JSON)
  query uncovered_commands         commands with no scenario (JSON)
  query ui_for AGG.COMMAND [--ui FILE]
                                   the forms, views and live routes that use a command,
                                   from the web crate's triad.ui.json (found under the
                                   current directory, or FILE), plus the live queries
                                   its events reach (JSON)
  mcp                              serve describe/check/query to an AI agent over MCP (stdio)

exit 2
```

## `describe --openapi` and `describe --mermaid`

Unreleased (0.2.0). On crates.io 0.1.0, `--openapi` is an unknown flag.

`describe --openapi` prints an OpenAPI 3.1 document for the routes `triad-http` serves for this model: `POST /{base}/{id}/commands` with one response per declared HTTP status (the error codes are listed in each description), `GET /{base}/{id}` and `GET /model`. Commands, events, errors, ids and states are components built from the JSON Schemas. A service built with [`triad_http::Api`](../crates/triad-http/src/api.rs) serves the same document at `GET /openapi.json`, with its real base paths. Base paths default to the aggregate name in kebab case, pluralized (`Account` → `/accounts`, `LedgerEntry` → `/ledger-entries`). The bank, ledger and tasks documents pass `openapi-spec-validator`.

`describe --mermaid` prints a [Mermaid](https://mermaid.js.org) flowchart: each command, the events it emits and the errors it can return. GitHub renders it inside a `mermaid` code block.

```console
$ cargo triad -p ledger-triad describe --mermaid
flowchart LR
  subgraph Ledger["Ledger (state-stored)"]
    direction LR
    Ledger_c_Record["Record"]:::command
    Ledger_c_Record --> Ledger_e_Recorded(["Recorded"]):::event
    Ledger_c_Record -.-> Ledger_x_ledger_zero_amount{{"ledger.zero_amount"}}:::error
    Ledger_c_Record -.-> Ledger_x_ledger_full{{"ledger.full"}}:::error
  end
  classDef command fill:#e8f0fe,stroke:#3367d6
  classDef event fill:#e6f4ea,stroke:#188038
  classDef error fill:#fce8e6,stroke:#c5221f
  classDef projection fill:#fff8e1,stroke:#f9ab00
```

Both flags print to stdout and cannot be combined with `--json`. `--openapi` always includes the schemas.

## `mcp`: the model as tools for an agent

Unreleased (0.2.0). The 0.1.0 model binary has no `mcp` command.

`cargo triad mcp` runs a [Model Context Protocol](https://modelcontextprotocol.io) server on stdin/stdout (JSON-RPC 2.0, protocol `2025-06-18`, no async runtime). Its tools run the same code as the commands on this page and return their output as text:

| Tool | Same as |
|---|---|
| `describe` (`aggregate`, `schemas`) | `describe --json --no-schemas [--aggregate NAME]` |
| `check` (`strict`, default true) | `check --json --strict` |
| `list_aggregates`, `uncovered_commands`, `scenarios_for` (`target`), `ui_for` (`target`) | `query ...` |
| `openapi`, `mermaid` | `describe --openapi`, `describe --mermaid` |

Register it in a project's `.mcp.json` (Claude Code and other MCP clients read it):

```json
{ "mcpServers": { "triad": { "command": "cargo", "args": ["triad", "mcp"] } } }
```

A failing gate is a normal answer (`isError: false`, with the failures in the text). A usage error such as an unknown aggregate comes back with `isError: true`.

## `cargo triad add aggregate`

Unreleased (0.2.0). `cargo install cargo-triad` (0.1.0) exits 2. The first line of the output is in [unreleased.md](unreleased.md). A git install of the tool still cannot `add` into a project pinned to `triad-rs-core` 0.1.0: the build exits 101 because `Variants` is missing. Both the tool and the libraries have to come from git.

```sh
cargo triad add aggregate LineItem            # EventSourced
cargo triad add aggregate Settings --state-stored
```

This writes `src/line_item.rs` with a `LineItem` aggregate: a `Create { name }` command, a `Created` event, `line_item.already_exists` (409) and `line_item.invalid_name` (422), and a scenario for each outcome. It uses the `Variants` and `DomainError` derives, so every name and HTTP status is written once. Then it adds `pub mod line_item;` and `.aggregate::<line_item::LineItem>(Persistence::EventSourced)` to `src/lib.rs`. If it cannot tell where those go, it prints them for you to paste. The project passes `cargo triad check --strict` straight away (the end-to-end tests check this). An existing file is never overwritten.

## `cargo triad add command` and `add event`

Unreleased (0.2.0).

```sh
cargo triad add command LineItem Archive --emits Archived
cargo triad add event LineItem Discontinued
```

`add command` edits the aggregate's file (`src/line_item.rs`, else `src/lib.rs`). It adds a unit variant `Archive` to `LineItemCommand`, a `decide` arm that returns `Ok(vec![LineItemEvent::Archived])`, `.command(CommandDecl::new(LineItemCommand::ARCHIVE).emits([LineItemEvent::ARCHIVED]))` before `.command_docs_of`, and a scenario named `TODO Archive: describe the behaviour`. When the aggregate has no `Archived` event, it is added too: a unit variant and an `evolve` arm. An existing event is reused only when it is a unit variant, because the generator cannot fill in fields. `add event` adds only the event and its `evolve` arm.

The project builds straight away, and `cargo triad check` fails on the `TODO` scenario name until you fill in the arm and the scenario and rename it. The gate is the to-do list. A command or event that exists already is refused (exit 2).

Both commands expect the layout `cargo triad add aggregate` writes (the `Variants` derive, `match command {` in `decide`, `match event {` in `evolve`, `.command_docs_of` in `declaration()`, `vec![` in `scenarios()`). In any other layout, such as the `Task` that `cargo triad new` writes, nothing is changed: it prints each snippet and where it goes, and exits 0.

## `cargo triad add component`

Unreleased (0.2.0).

```sh
cargo triad -p my-app-web add component stock_card
```

This writes `src/components/stock_card.rs` in the package that depends on `triad-rs-web`: a
`StockCardProps` struct, a `StockCardVariant` enum, the `stock_card` render function, a
`component()` gallery entry with two examples, and an `insta` snapshot test over every example.
Then it adds `pub mod stock_card;` and `.component(stock_card::component())` to
`src/components/mod.rs`, and writes that file with a `gallery()` function if it is missing. It
prints any of `insta`, `schemars` and `serde` that the package's `Cargo.toml` lacks. Mount the
gallery with `WebApp::gallery(components::gallery())`; debug builds serve it at
`/_triad/components` ([web.md](web.md#component-gallery)).

## `cargo triad dev`

Unreleased (0.2.0). The 0.1.0 tool does not have this command.

```sh
cargo triad dev              # gate + server, restarted on every save
cargo triad dev --no-server  # only the gate
```

`dev` watches `src/`, `tests/`, `Cargo.toml` and `Cargo.lock` by polling file times (no watcher dependency). After each change it runs `check` (add `--strict` for the strict gate) and restarts the app: `cargo run --bin web` when the project has `src/bin/web/` (`cargo triad new --with web`), otherwise `cargo run --bin server` when it has `src/bin/server.rs` (`--with http`). Open web pages reload themselves after the restart (debug builds). If the build fails, the server stays stopped until the next change. Ctrl-C stops both.

## Planned commands (not built)

These appear in [DESIGN.md](../design/DESIGN.md) and **do not exist yet**:

- `triad test --json`
- `triad diff`
- the `affected`, `path` and `explain_error` queries
- `triad schema catalog`
- a dev loop that also starts Postgres and the AWS emulators (today `cargo triad dev` reruns the gate and restarts your server)

Calling one of them today gives `error: unknown command` (exit 2).

## `scripts/check-docs.sh`

```sh
scripts/check-docs.sh
```

This runs the docs and examples checks, none of which needs Docker, a database or AWS:

- Markdown link and anchor check;
- the CLI output on this page;
- `bash -n` on all scripts, plus `shellcheck` if it is installed;
- `docker compose config`;
- `hadolint`;
- `terraform fmt`, then `init -backend=false` and `validate` for `examples/aws-deploy/terraform` and `envs/local`, `envs/dev`, `envs/prod`, `envs/bootstrap`.

A tool that is not installed is reported as `SKIPPED`. CI installs all of them.
