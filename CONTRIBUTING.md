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
- Pull requests start from [.github/pull_request_template.md](.github/pull_request_template.md).

## Adding a triad-rs migration

triad-rs's own schema changes are SQL files in `crates/triad-store-postgres/migrations/`. [ADR 0004](docs/adr/0004-migrations.md) says who migrates what. A new triad-rs migration follows these rules:

- Add a **new file**. Never edit a migration that has been released.
- Forward only, and safe to re-run (`IF NOT EXISTS`, `ADD COLUMN IF NOT EXISTS`). There is no down migration.
- It must **work while servers on the previous release are still running**. Add tables, columns and indexes. Removing or renaming something takes two releases: the first stops using it, the second removes it.
- It **never changes an event's payload**. It may change what is stored around an event (as 0.2.0 did with event ids).
- Each migration gets a line in `CHANGELOG.md`. If it does more than add, also add a note in [docs/upgrading.md](docs/upgrading.md).

`scripts/check.sh` fails if a new migration contains `DROP`, `RENAME`, `ALTER ... TYPE` (`COLUMN` is optional), `SET NOT NULL`, `ADD COLUMN ... NOT NULL` without a `DEFAULT`, `DELETE`, `TRUNCATE`, `UPDATE ... payload`, `CREATE UNIQUE INDEX` or `ADD CONSTRAINT`. The second release of a two-release removal is the exception. Put this comment in that file so a reviewer can see the break was deliberate:

```sql
-- triad-migration: reviewed
```

A test keeps the checksum of every migration file. After you add a file, append it to the list (this refuses to change a checksum that is already there, and it refuses when `CI` is set):

```sh
TRIAD_UPDATE=1 cargo test -p triad-rs-store-postgres --test migrations
```

## Commit messages

This repository uses [Conventional Commits](https://www.conventionalcommits.org/).
Release notes are generated from them with [git-cliff](https://git-cliff.org)
(`cliff.toml`, output `CHANGELOG.md`). Nothing is published or tagged automatically.

### Format

```
<type>(<scope>): <short summary>

Optional body, wrapped at 72 characters, explaining why.

Optional footer:
BREAKING CHANGE: what changed and how to adapt.
```

The header is at most 100 characters. A blank line separates the header from
the body, and the body from any footer. `BREAKING CHANGE:` in the footer (or
`!` after the type, as in `refactor!: …`) marks a breaking change.

### Types

| Type | Use it for |
|---|---|
| `feat` | A new feature |
| `fix` | A bug fix |
| `docs` | Documentation only |
| `style` | Formatting, no behaviour change |
| `refactor` | A behaviour-preserving code change |
| `perf` | A performance improvement |
| `test` | Tests only |
| `build` | Build system, dependencies, packaging |
| `ci` | CI configuration |
| `chore` | Maintenance that does not fit the others |
| `revert` | A revert |

### Scopes

Optional but preferred when the change is local to one area: `core`, `cli`,
`runtime`, `store-postgres`, `http`, `cargo-triad`, `examples`, `docker`,
`aws-deploy`, `plugin`. New scopes are allowed (the linter warns, it does
not fail).

### Examples

```
feat(http): add GET /model to the axum router
docs: add the migration guide
chore: set the workspace version to 0.1.0
refactor!: rename crates to triad-rs-*

BREAKING CHANGE: package names on crates.io are now triad-rs-core, …
```

CI checks every push to `main` with `wagoid/commitlint-github-action` and
`commitlint.config.mjs`. Locally:

```sh
npx --yes commitlint --from origin/main --to HEAD --config commitlint.config.mjs
```

To refresh the changelog (does not tag or publish):

```sh
git-cliff --unreleased -o CHANGELOG.md
```
