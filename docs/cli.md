# CLI reference

**Works today.** Install once, then use it in any project:

```sh
cargo install --git https://github.com/justhamade/triad-rs cargo-triad     # see the quickstart for private-repo auth
cargo triad new my-app                                                  # a standalone project
cd my-app && cargo triad check
```

`cargo triad` is a Cargo [external subcommand](https://doc.rust-lang.org/cargo/reference/external-tools.html#custom-subcommands) (the `cargo-triad` binary). It does three things:

| Command | What it does |
|---|---|
| `cargo triad new NAME [source options]` | scaffold a standalone project with a sample aggregate, six scenarios, the model binary, `AGENTS.md`, `CLAUDE.md` and the agent skills |
| `cargo triad doctor [--build]` | check the toolchain and the project wiring (exit 1 on a failure) |
| `cargo triad [-p PKG] describe\|check\|query ...` | build and run the project's model binary and pass its exit code through |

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
  cargo triad new <name> [source options]

NAME is a lowercase Rust package name (letters, digits, `-` or `_`, starting with a letter).
It is created as ./<name>; an existing directory is never overwritten.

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
  cargo triad new <name> [source options]   create ./<name> (a standalone project)
  cargo triad doctor [--build]              check the toolchain and the project wiring
  cargo triad [-p PKG] [--workspace] <command> [args]
                                         run one model binary, or every one with --workspace:
      cargo triad describe [--json] [--aggregate NAME] [--no-schemas]
      cargo triad check [--json] [--strict] [--against FILE]
      cargo triad query uncovered_commands | scenarios_for AGG.COMMAND | list_aggregates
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
bank (fnv1a64:884fa0dd74f57143)
- Account [event_sourced]: A customer's bank account. The balance may go negative down to the overdraft limit.
    commands: Open, Deposit, Withdraw
    events:   Opened, Deposited, Withdrawn
scenario coverage: 3/3
```

`--json` prints the full catalog. JSON Schemas make up most of its size: the bank catalog is about 23 KB with schemas and 14 KB with `--no-schemas`.

- `--aggregate NAME` keeps one aggregate.
- `--no-locations` drops `registered_at` and scenario `source` paths. This is the form committed as `triad.model.json`.

```console
$ cargo triad -p bank-triad describe --json --no-schemas --aggregate Account | head -20
{
  "catalog_version": 1,
  "generator": "triad-rs 0.1.0",
  "language": "rust",
  "app": "bank",
  "model_hash": "fnv1a64:884fa0dd74f57143",
  "aggregates": [
    {
      "name": "Account",
      "doc": "A customer's bank account. The balance may go negative down to the overdraft limit.",
      "persistence": "event_sourced",
      "registered_at": "examples/bank/src/lib.rs:13",
      "rust_types": {
        "state": "bank::account::Account",
        "command": "bank::account::AccountCommand",
        "event": "bank::account::AccountEvent",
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
  check [--json] [--strict] [--all-results] [--against FILE]
                                   run scenarios + coverage gate (exit 1 on failure);
                                   --against compares stored events to a committed catalog
                                   (triad.model.json) and fails on a breaking change;
                                   --json lists only failing scenarios unless --all-results
  query list_aggregates            compact aggregate list (JSON)
  query scenarios_for AGG.COMMAND  scenarios exercising a command (JSON)
  query uncovered_commands         commands with no scenario (JSON)

exit 2
```

## `check`: scenarios and the coverage gate

```text
check [--json] [--strict] [--all-results]
```

```console
$ cargo triad -p bank-triad check --strict
12 scenarios, 0 failed, PASS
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
  "model_hash": "fnv1a64:884fa0dd74f57143",
  "passed": true,
  "scenarios_run": 12,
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
    "source": "examples/bank/src/account.rs:293",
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
            "events": [
              {
                "Opened": {
                  "overdraft_limit_cents": 100,
                  "owner": "alice"
                }
              }
            ]
          },
          {
            "state_eq": {
              "balance_cents": 0,
              "overdraft_limit_cents": 100,
```

```console
$ cargo triad -p bank-triad query scenarios_for Account.deposit; echo "exit $?"
error: unknown command `deposit` on `Account` (known: Open, Deposit, Withdraw; names are case-sensitive)

triad <command>

  describe [--json] [--aggregate NAME] [--no-schemas] [--no-locations]
                                   print the model catalog (schemas dominate its size;
                                   --no-locations gives the committable form)
  check [--json] [--strict] [--all-results] [--against FILE]
                                   run scenarios + coverage gate (exit 1 on failure);
                                   --against compares stored events to a committed catalog
                                   (triad.model.json) and fails on a breaking change;
                                   --json lists only failing scenarios unless --all-results
  query list_aggregates            compact aggregate list (JSON)
  query scenarios_for AGG.COMMAND  scenarios exercising a command (JSON)
  query uncovered_commands         commands with no scenario (JSON)

exit 2
```

## Planned commands (not built)

These appear in [DESIGN.md](DESIGN.md) and **do not exist yet**:

- `triad test --json`
- `triad dev`
- `triad diff`
- the `affected`, `path` and `explain_error` queries
- `triad schema catalog`
- an MCP server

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
- `terraform fmt`, `init -backend=false` and `validate`.

A tool that is not installed is reported as `SKIPPED`. CI installs all of them.
