# triad-rs Claude Code plugin

Teaches Claude Code (or any agent that reads Markdown skills) how to work in a triad-rs codebase. It covers writing aggregates and scenarios, driving the per-app CLI, and running the service locally, on Ministack, with Docker, or on AWS.

The skills describe **only what works today**. Planned features are listed as planned, so the agent does not invent them. See [docs/status.md](../docs/status.md).

## Skills

| Skill | When it loads |
|---|---|
| `using-triad` | Any mention of triad-rs. Entry point: golden rules, the minimal shape, and a map of the other skills |
| `triad-aggregate` | Writing or changing state, commands, events, errors, `decide`/`evolve`, declarations, invariants, `app()` |
| `triad-scenarios` | given/when/then scenarios, gate violations, strict coverage, reading failures |
| `triad-cli` | `cargo triad new` / `doctor` / `describe` / `check` / `query`, flags, exit codes, JSON; `scripts/check.sh` and `scripts/check-docs.sh` |
| `triad-infra` | Runtime, stores, Postgres, outbox, HTTP, bank-server env vars, Ministack, Docker, Terraform. Includes safety rules |
| `triad-discovery` | A vague idea and no model yet: interview, event storming lite, glossary, aggregates, first scenarios, then `cargo triad new` |
| `triad-migration` | Moving an existing service over, one bounded context at a time |
| `triad-web` | A server-rendered UI with triad-rs-web: views, forms that send commands, live pages, the form check |
| `triad-testing-sim` | Which test layers exist, and what to do until property tests and simulation (planned) exist |

## Commands

| Command | What it does |
|---|---|
| `/triad-rs:new` | `cargo triad new`, then the first aggregate and scenarios; run the gate |
| `/triad-rs:discover` | Interview, write `docs/domain/*.md`, scaffold, stub scenarios, gate |
| `/triad-rs:migrate` | Inventory a legacy service, propose contexts, characterization scenarios, scaffold, gate |
| `/triad-rs:aggregate` | Add an aggregate, or a command to an aggregate |
| `/triad-rs:scenario` | Add scenarios until `check --strict` passes |
| `/triad-rs:check` | Run the gate and the repo checks; fix failures by kind |
| `/triad-rs:deploy` | local / postgres / ministack / docker; for AWS it only prepares and validates |

## Install

```text
/plugin marketplace add justhamade/triad-rs
/plugin install triad-rs@triad-rs
```

The marketplace add needs git access, because the repository is private. Without that access the command 404s. For plugin development, symlink a local clone instead: `ln -s "$PWD/plugin" ~/.claude/plugins/triad-rs`. The published CLI is `cargo install cargo-triad` (0.1.0). Unreleased commands (`add`, `dev`, `--with`) need `cargo install --git https://github.com/justhamade/triad-rs cargo-triad` and a project that also depends on that git URL ([docs/unreleased.md](../docs/unreleased.md)).

**Not yet verified in a live Claude Code session.** The structure mirrors the TriadJS plugin, and `scripts/check-docs.sh` checks the frontmatter and links.
