# CLAUDE.md

Read [AGENTS.md](AGENTS.md) first. Its rules and commands apply to Claude Code unchanged. The principles are in [docs/ai-agent-guide.md](docs/ai-agent-guide.md#principles) and [README.md](README.md#principles).

- **Done** means `scripts/check.sh` exits 0 and prints `ALL CHECKS PASSED`, and `cargo deny --locked check` exits 0. For changes to docs or examples, `scripts/check-docs.sh` must also exit 0.
- **Install, don't clone, to use triad-rs:** `cargo install cargo-triad`, then `cargo triad new my-app`. The clone is for contributors ([CONTRIBUTING.md](CONTRIBUTING.md)). Vague idea? [docs/discovery.md](docs/discovery.md). Existing service? [docs/migration.md](docs/migration.md).
- **Ask the model, don't grep it:** `cargo triad -p bank-triad describe --json --no-schemas`, `query uncovered_commands`, `query scenarios_for Agg.Cmd`, `check --json --strict`. Swap `bank` for `ledger` or `tasks`.
- **Skills:** when the triad-rs plugin is installed, the `using-triad` skill loads automatically, and `/triad-rs:new|aggregate|scenario|check|deploy|discover|migrate` are available. Without the plugin, read `plugin/skills/*/SKILL.md` directly; they are plain Markdown.
- **Only real features.** Check [docs/status.md](docs/status.md) before you use anything. `#[derive(Model)]`, property tests, simulation, persistent snapshots and AsyncAPI are planned, not built. `#[derive(Variants, DomainError)]`, `describe --openapi|--mermaid`, `mcp`, `cargo triad add aggregate|dev` and `new --with http|web` exist. The web UI is `triad-rs-web` ([docs/web.md](docs/web.md)): forms are commands, never JSON. Auth is a hook (`AggregateRoute::authorize`), not a built-in identity system. Patterns for projections and process managers: [docs/patterns.md](docs/patterns.md).
- **Never** run anything against real AWS, push images, or apply Terraform unless the user asked for exactly that.
