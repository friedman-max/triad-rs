# Publishing to crates.io

> **Not done: needs Justin's go-ahead.** Nothing in this repository has been published. Every
> command below that uploads is marked **(uploads)**. The dry-run commands are safe and were run
> on 2026-12-03 (see [Verified](#verified)).

Until the crates are published, install and depend on triad-rs from git (see the
[quickstart](quickstart.md#1-install)). After publishing (and the rename in blocker 1),
`cargo install cargo-triad` and `cargo add` work without a git URL. **Never run `cargo add
triad-core` or `triad-cli` today:** crates.io would give you someone else's crate.

## Blockers that need a decision first

| # | Blocker | Details |
|---|---|---|
| 1 | **Two crate names are taken** | On 2026-12-03, crates.io already has `triad-core` (0.3.2) and `triad-cli` (0.3.2), owned by someone else. Both describe an unrelated "claim verification" project. `triad-runtime`, `triad-http`, `triad-store-postgres`, `triad-rs` and `cargo-triad` returned "does not exist"; names can be taken at any time, so re-check right before publishing. Cargo cannot publish `triad-core`/`triad-cli` from this repo. **Pick new names** (for example `triad-rs-core` and `triad-rs-cli`) and rename the packages. A package can keep its library name with `[lib] name = "triad_core"`, so `use triad_core::…` in user code does not change. Until then `cargo add triad-core` would fetch the wrong crate, so the docs only show git dependencies, and `cargo triad new --version` is a hard error. After the rename, update the names that `cargo-triad` hard-codes: the scaffold dependencies (`scaffold.rs`, `Source::dependency`), the model-binary detection (`candidates` in `project.rs`) and `doctor`; generate `triad-core = { package = "<new name>", version = "..." }` so user code keeps `use triad_core::…`. |
| 2 | No LICENSE files | Manifests say `MIT OR Apache-2.0`, but the repository has no `LICENSE-MIT` / `LICENSE-APACHE`. Add them (the MIT text needs the copyright holder's name) before publishing. |
| 3 | First publish needs an API token | crates.io [Trusted Publishing](https://crates.io/docs/trusted-publishing) only works for crates that already exist, so the first version of each crate is published by hand with a token. |
| 4 | Version number | The workspace is `0.0.1`. Decide whether the first release is `0.0.1` or `0.1.0`. |
| 5 | MSRV of `bank-server` | Not published (`publish = false`), but the AWS SDK needs Rust 1.88. All publishable crates build on Rust 1.85. |

## What is publishable

| Crate | Role | Depends on (within this repo) |
|---|---|---|
| `triad-core` | pure core | none |
| `triad-cli` | per-app CLI library | `triad-core` |
| `triad-runtime` | async runtime and `Store` port | `triad-core` |
| `triad-http` | axum routes | `triad-core`, `triad-runtime` |
| `triad-store-postgres` | Postgres `Store` | `triad-runtime` |
| `cargo-triad` | `cargo triad` subcommand | none (its generated projects depend on `triad-core` and `triad-cli`) |

The examples (`bank`, `ledger`, `tasks`, their `*-triad` and `*-server` crates) are `publish = false`.
Each publishable crate has `description`, `license`, `repository`, `readme`, `keywords`,
`categories`, `rust-version` and `version` fields on its path dependencies (workspace-level
`version = "0.0.1"` entries in the root `Cargo.toml`).

## Order

A crate can only be published after the crates it depends on are on the registry (and indexed):

1. `triad-core`
2. `triad-cli`, `triad-runtime` (either order)
3. `triad-http`, `triad-store-postgres` (either order)
4. `cargo-triad` (independent; publish last, because re-enabling `cargo triad new --version` needs the renamed core and cli crates on the registry)

```sh
# Dry runs: safe, upload nothing.
cargo publish --workspace --dry-run          # orders the crates itself
cargo publish -p triad-core --dry-run        # or one at a time

# (uploads) The real thing, one crate at a time, waiting for the index between crates:
cargo login                                  # paste an API token; never commit it
cargo publish -p triad-core
cargo publish -p triad-cli
cargo publish -p triad-runtime
cargo publish -p triad-http
cargo publish -p triad-store-postgres
cargo publish -p cargo-triad
# or, in one go (cargo orders and waits): cargo publish --workspace
```

`cargo publish` also needs a clean git tree (or `--allow-dirty`), and a published version can
never be changed or deleted. It can only be yanked (`cargo yank --version 0.0.1 triad-core`).

## After publishing

1. Make `cargo triad new` default to crates.io versions (today the default is a git
   dependency and `--version` is refused, see blocker 1) and allow `--version X`.
2. Update the quickstart's install line to `cargo install cargo-triad`.
3. Tag the release, for example `git tag v0.1.0 && git push origin v0.1.0`.

## Do you need CI/CD to ship a crate?

No. `cargo publish` from a laptop is a complete release process: you log in with a token, run the
command, done. Small projects often do exactly that. CI is still recommended once more than one
person can release, because it:

- runs `scripts/check.sh` and the dry run on the exact tagged commit, so you never ship from a dirty or
  stale working tree;
- keeps long-lived publish tokens off laptops. crates.io **Trusted Publishing** exchanges a GitHub
  OIDC identity for a token that expires after 30 minutes, so there is no secret to store or
  rotate (current docs: <https://crates.io/docs/trusted-publishing>; it needs the crate to exist
  already, the repository on GitHub or GitLab, and you as an owner);
- puts a human gate in front of the upload (a GitHub environment with required reviewers).

[`.github/workflows/release.yml`](../.github/workflows/release.yml) is written for this. It runs on
version tags (`v*`), checks that the tag equals the workspace version, runs `scripts/check.sh`
(fmt, clippy, tests, denylist) and then `cargo publish --workspace --dry-run --locked`.
**It only dry-runs.** The real publish job is commented out, with the four steps that must happen
first (resolve names, first manual publish, add the Trusted Publisher, create the `release`
environment). It has not been run on GitHub yet.

Tools that automate more of the loop (none are set up here; all exist on crates.io):

| Tool | What it does |
|---|---|
| [release-plz](https://release-plz.dev) | Opens a release PR that bumps versions and the changelog from conventional commits, and publishes on merge. Works with Trusted Publishing |
| [cargo-release](https://github.com/crate-ci/cargo-release) | Local command: bumps versions, tags, publishes, pushes. Good for manual releases |
| [cargo-dist](https://github.com/axodotdev/cargo-dist) | Builds prebuilt binaries for several platforms and attaches them to a GitHub Release, with installer scripts. The right tool for shipping `cargo-triad` without a Rust toolchain |
| [cargo-binstall](https://github.com/cargo-bins/cargo-binstall) | Lets users run `cargo binstall cargo-triad` and download a prebuilt binary instead of compiling. It reads `[package.metadata.binstall]` from `Cargo.toml` (or guesses the GitHub Releases layout), so it pairs with cargo-dist. **Planned**; not configured |

For a framework whose users are Rust developers, `cargo install cargo-triad` (compile once) is
fine. Prebuilt binaries become worthwhile when people who do not have Rust installed need the tool.

## Verified

Run on 2026-12-03 with cargo 1.100.1:

- `cargo publish --workspace --dry-run --locked --allow-dirty` exits 0 and packages and verifies
  (builds from the packaged sources) all six crates, with no manifest warnings. Output ends each
  crate with `warning: aborting upload due to dry run`.
- `cargo package -p cargo-triad --list` includes the templates and the bundled skills.
- Dry runs do not check crate name ownership, so they pass even though `triad-core` and
  `triad-cli` are taken (blocker 1).
- **Not verified:** a real publish; crates.io Trusted Publishing; the `release.yml` workflow on
  GitHub.
