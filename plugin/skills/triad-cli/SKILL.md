---
name: triad-cli
description: Use when running or interpreting the per-app triad-rs CLI (`cargo triad describe|check|query|help`), its flags (--json, --strict, --all-results, --aggregate, --no-schemas, --no-locations), exit codes, or the JSON it prints; also for scripts/check.sh and scripts/check-docs.sh.
---

# `cargo triad` and the per-app model binary

Install the tool once: `cargo install cargo-triad` (crates.io, 0.1.0). Never run `cargo add triad-core` or `triad-cli`: those names on crates.io belong to an unrelated project; the packages are `triad-rs-core` and `triad-rs-cli`, which `cargo triad new` pins for you. `cargo triad` is a Cargo external subcommand with three jobs:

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
| `query list_projections` | declared projections (lifecycle, storage, reads) | 0 |
| `query list_queries` | declared queries (route, projection, parameters) | 0 |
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
| `scripts/check.sh` | **triad-rs repository only.** fmt check, clippy `-D warnings`, `cargo test --workspace`, and the dependency denylist for domain crates. Prints `ALL CHECKS PASSED`. A standalone project uses `cargo test` and `cargo triad check --strict` instead | Rust |
| `scripts/check-docs.sh` | Markdown links and anchors; re-runs every `$ ` block in `docs/cli.md` and compares the output; skill frontmatter; `bash -n`/shellcheck; compose config; hadolint; terraform validate. Prints `DOCS CHECKS PASSED` | Python 3; other tools are optional (`SKIPPED`) |

Always check the **exit code** (`scripts/check.sh; echo $?`). Do not rely only on grepping the output.

## Planned (do not call)

`triad test`, `triad diff`, `triad schema`, and the `affected`/`path`/`explain_error` queries. Each fails with `unknown command` (exit 2). These exist on main and are **unreleased (0.2.0)**: `describe --openapi`, `describe --mermaid`, `mcp`, `cargo triad add aggregate NAME`, `cargo triad new --with http[,postgres][,web]` and `cargo triad dev` (see `docs/cli.md`). `cargo install cargo-triad` is 0.1.0 and has none of them; `add` then prints `unknown command`. To use them: `cargo install --git https://github.com/justhamade/triad-rs cargo-triad` and `cargo triad new <name> --git https://github.com/justhamade/triad-rs` (private repo; needs read access). A project pinned to `triad-rs-core` 0.1.0 cannot compile `add` (`Variants` is not in that crate). Do not mix the git tool with a 0.1.0 pin.
