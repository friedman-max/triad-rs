# Contributing to triad-rs

**You do not need this page to use triad-rs.** To build an app with it, install the tooling and create a project; see the [quickstart](docs/quickstart.md). Clone the repository when you want to change the framework, change the docs or the plugin, or run the bundled examples.

## Set up

```sh
git clone https://github.com/justhamade/triad-rs        # private for now: needs `gh auth setup-git` or SSH
cd triad-rs
scripts/check.sh
```

`scripts/check.sh` is the one command CI and agents run. It runs `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, every test, and the dependency denylist, and ends with `ALL CHECKS PASSED`. The first run compiles the AWS SDK for `bank-server` and takes a few minutes. MSRV is 1.85 for the core crates; `bank-server` needs 1.88.

`scripts/check-docs.sh` checks Markdown links, re-runs every `$ ` command shown in `docs/cli.md`, `docs/quickstart.md` and `docs/tutorial.md` and compares the output, validates the plugin manifests and skill lists, and lints the shell scripts, Compose file, Dockerfile and Terraform when those tools are installed. Run `python3 scripts/check_docs.py --update-cli` after a model change to refresh the documented output, and review the diff.

## Run the examples from the clone

The examples are workspace members, so `cargo triad` needs `-p` to pick one (or call the binary directly):

```sh
cargo run -q -p bank-triad -- check --strict      # same as: cargo triad -p bank-triad check --strict
cargo run -p bank-server                          # in-memory HTTP service on :8080
```

Install your working copy of the tool with `cargo install --path crates/cargo-triad`. To scaffold a project against your checkout instead of the git repository, use `cargo triad new my-app --path-to-triad /path/to/triad-rs` (a hidden option, meant for testing).

## Rules of the repository

- Every page uses three labels: **works today**, **written, not yet run**, **planned**. Never describe something that is not built as working.
- Every command and output shown in the docs must have been run. The console blocks in `docs/cli.md`, `docs/quickstart.md` and `docs/tutorial.md` are re-run by `scripts/check-docs.sh`.
- If you change a skill in `plugin/skills/`, run `scripts/sync-cargo-triad-templates.sh`. `cargo triad new` embeds a copy of each skill, and a test fails when the copies differ.
- If you change the project template in `crates/cargo-triad/templates/`, run `cargo test -p cargo-triad`; the end-to-end tests scaffold, build and gate a real project.
- Small commits, one topic each. Do not publish to crates.io from a laptop; see [docs/publishing.md](docs/publishing.md).
