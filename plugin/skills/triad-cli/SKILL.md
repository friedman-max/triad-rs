---
name: triad-cli
description: Use when running or interpreting the per-app triad-rs CLI (`cargo triad describe|check|query|help`), its flags (--json, --strict, --all-results, --aggregate, --no-schemas, --no-locations), exit codes, or the JSON it prints; also for scripts/check.sh and scripts/check-docs.sh.
---

# `cargo triad` and the per-app model binary

Install the tool once: `cargo install --git https://github.com/justhamade/triad-rs cargo-triad`. The repository is private: if Cargo cannot authenticate, ask the user before running `gh auth setup-git` (it edits their global `~/.gitconfig`), or set `CARGO_NET_GIT_FETCH_WITH_CLI=true` for the one command. Until the work is merged to `main`, add `--branch docs-examples`. Never run `cargo add triad-core` or `triad-cli` from crates.io: those names belong to an unrelated project. `cargo install cargo-triad` from crates.io is **planned** (not published). `cargo triad` is a Cargo external subcommand with three jobs:

| Command | Does |
|---|---|
| `cargo triad new NAME [--git URL] [--branch B\|--tag T\|--rev R]` | Scaffold a standalone project (sample aggregate, 6 scenarios, binary, `AGENTS.md`, skills). Never overwrites a directory |
| `cargo triad doctor [--build]` | Check rustc (1.85+), the project wiring and the dependencies; exit 1 on a failure |
| `cargo triad [-p PKG] <describe\|check\|query ...>` | Build and run the project's model binary; its exit code is passed through |

The model binary is the app's own tiny `triad` binary (`main` calls `triad_cli::run(app(), args)`). `cargo triad` picks it from `[package.metadata.triad] bin`, else a bin named `triad`, else the only bin of a package named `*-triad`. In a workspace with several apps (this repo's `examples/`) use `-p`: `cargo triad -p bank-triad check`. Without the tool installed: `cargo run -q -p bank-triad -- check`. Exit 2 = usage error or no model binary found; 101 = the project did not compile.

```sh
cargo triad --help
```

| Command | Output | Exit |
|---|---|---|
| `describe [--json] [--aggregate NAME] [--no-schemas] [--no-locations]` | Summary, or the catalog JSON | 0, or 2 on an unknown aggregate |
| `check [--json] [--strict] [--all-results]` | `N scenarios, M failed, PASS|FAIL`, or the JSON report | 0 pass, 1 fail |
| `query list_aggregates` | `[{name, doc, persistence, commands, events}]` | 0 |
| `query uncovered_commands` | `["Agg.Cmd", …]`, or `[]` | 0 |
| `query scenarios_for AGG.COMMAND` | The scenarios as JSON (`given`, `steps[].when/ctx/then`) | 0, or 2 on an unknown name (case-sensitive) |

Exit code 2 means a usage error. Parsing is strict: unknown flags and stray arguments are errors, and the message lists valid names.

## Tips for agents

- Start with `describe --json --no-schemas` (bank: about 14 KB). Add schemas only for the one aggregate you are editing: `describe --json --aggregate X`.
- `check --json` lists only **failing** scenarios. `--all-results` (which requires `--json`) lists all of them.
- Violation kinds are a closed snake_case set. The table is in `docs/cli.md`. Handle each kind by name.
- `--no-locations` gives the committed `triad.model.json` form. **Do not** write that file by hand; use `TRIAD_UPDATE=1 cargo test -p <app> --test snapshot`.

## Repo scripts

| Script | Does | Needs |
|---|---|---|
| `scripts/check.sh` | fmt check, clippy `-D warnings`, `cargo test --workspace`, and the dependency denylist for domain crates. Prints `ALL CHECKS PASSED` | Rust |
| `scripts/check-docs.sh` | Markdown links and anchors; re-runs every `$ ` block in `docs/cli.md` and compares the output; skill frontmatter; `bash -n`/shellcheck; compose config; hadolint; terraform validate. Prints `DOCS CHECKS PASSED` | Python 3; other tools are optional (`SKIPPED`) |

Always check the **exit code** (`scripts/check.sh; echo $?`). Do not rely only on grepping the output.

## Planned (do not call)

`triad test`, `triad dev`, `triad diff`, `triad schema`, the `affected`/`path`/`explain_error` queries, MCP, and installing from crates.io. Today each of these fails with `unknown command` (exit 2).
