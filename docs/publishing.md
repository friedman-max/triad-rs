# Publishing to crates.io

> **0.1.0 is on crates.io**, built from commit `316463f` (the crate's `.cargo_vcs_info.json` says so). **0.2.0 is approved and prepared;
> Justin publishes it by hand** ([The 0.2.0 release](#the-020-release)). Agents never run a command
> marked **(uploads)**.

`cargo install cargo-triad` installs **0.1.0**. That binary's `new` still writes a git
dependency and rejects `--version`. It does not pin `=0.1.0` by itself. A binary built from
this tree does: the default pin is `=0.2.0` (not on crates.io yet) and `--version 0.1.0` writes
the crates.io lines. **Never run `cargo add triad-core` or `triad-cli`:** those names on
crates.io belong to an unrelated project (see [Names](#crate-names)). A checkout of this
repository is newer than 0.1.0; that code is not published until a release is cut.

## Blockers that need a decision first

| # | Blocker | Details |
|---|---|---|
| 1 | ~~Two crate names are taken~~ **Resolved** | See [Crate names](#crate-names). |
| 2 | ~~No LICENSE files~~ **Resolved** | The repository is MIT, matching TriadJS (`LICENSE` in that project is MIT, copyright "Triad contributors"). triad-rs uses a single [LICENSE](../LICENSE) (MIT, Copyright (c) 2026 Justin Hamade) rather than the Rust-community dual MIT OR Apache-2.0, so the siblings stay aligned. Every manifest has `license.workspace = true` (`license = "MIT"`). Cargo does not auto-include a workspace-root LICENSE in member packages, so each publishable crate also has a copy of that file as `crates/<name>/LICENSE`. `cargo package --list` includes it. The manifests use only the SPDX `license` field (not `license-file`), because Cargo warns when both are set for a standard SPDX expression. |
| 3 | First publish needs an API token | crates.io [Trusted Publishing](https://crates.io/docs/trusted-publishing) only works for crates that already exist, so the first version of each crate is published by hand with a token. |
| 4 | ~~Version number~~ **Resolved for 0.1.0** | **0.1.0** is the published release. This repository's workspace is **0.2.0** and is not published. Under SemVer, 0.x still signals that the API may change without a 1.0 stability promise. See [upgrading.md](upgrading.md). |
| 5 | MSRV of `bank-server` | Not published (`publish = false`), but the AWS SDK needs Rust 1.88. All publishable crates build on Rust 1.85. |

## Crate names

Checked against crates.io on 2026-12-03 (`GET https://crates.io/api/v1/crates/<name>` with a
documented User-Agent; 404 means the name is free). `triad-core` 0.3.2 and `triad-cli` 0.3.2
are taken by an unrelated "claim verification" project, so this repository cannot publish
under those names. `triad-runtime`, `triad-http`, `triad-store-postgres`, `triad-rs` and
`cargo-triad` were free, but a mixed set (`triad-rs-core` next to `triad-runtime`) would be
easy to confuse with the unrelated crates. The whole library family therefore uses the
`triad-rs-*` prefix, which matches the repository name, was free, and does not squat on
short names.

| Directory | crates.io package | Rust `use` path | Why |
|---|---|---|---|
| `crates/triad-core` | `triad-rs-core` | `triad_core` | `triad-core` is taken |
| `crates/triad-cli` | `triad-rs-cli` | `triad_cli` | `triad-cli` is taken |
| `crates/triad-runtime` | `triad-rs-runtime` | `triad_runtime` | same family prefix |
| `crates/triad-http` | `triad-rs-http` | `triad_http` | same family prefix |
| `crates/triad-store-postgres` | `triad-rs-store-postgres` | `triad_store_postgres` | same family prefix |
| `crates/triad-macros` | `triad-rs-macros` | `triad_macros` | same family prefix (new in 0.2.0) |
| `crates/triad-web` | `triad-rs-web` | `triad_web` | same family prefix (new in 0.2.0) |
| `crates/cargo-triad` | `cargo-triad` | (binary `cargo-triad`) | was free; Cargo runs `cargo-<name>` as `cargo <name>`, so the subcommand stays `cargo triad` |

Each library crate sets `[lib] name = "triad_*"` so `use triad_core::…` does not change.
Generated projects depend on them as
`triad-core = { package = "triad-rs-core", version = "=0.1.0" }`.
`cargo triad new --version 0.1.0` writes that pin (`--version ^0.1` is kept as a requirement).
`--git` is still available for a checkout. Re-check the names immediately before the next
publish: a free name can be taken at any time.

## What is publishable

| Crate | Role | Depends on (within this repo) |
|---|---|---|
| `triad-rs-core` | pure core | none |
| `triad-rs-cli` | per-app CLI library | `triad-rs-core` |
| `triad-rs-runtime` | async runtime and `Store` port | `triad-rs-core` |
| `triad-rs-http` | axum routes | `triad-rs-core`, `triad-rs-runtime` |
| `triad-rs-store-postgres` | Postgres `Store` | `triad-rs-runtime` |
| `triad-rs-macros` | `#[derive(Variants, DomainError)]` (new in 0.2.0) | none |
| `triad-rs-web` | server-rendered UI adapter (new in 0.2.0) | `triad-rs-core`, `triad-rs-runtime`, `triad-rs-http` |
| `cargo-triad` | `cargo triad` subcommand | none (its generated projects depend on `triad-rs-core` and `triad-rs-cli`) |

The examples (`bank`, `ledger`, `tasks`, their `*-triad` and `*-server` crates) are `publish = false`.
Each publishable crate has `description`, `license`, `repository`, `readme`, `keywords`,
`categories`, `rust-version` and `version` fields on its path dependencies (the workspace
`version` is `0.2.0`).

## Order

A crate can only be published after the crates it depends on are on the registry (and indexed):

1. `triad-rs-macros`
2. `triad-rs-core` (its `derive` feature uses `triad-rs-macros`)
3. `triad-rs-cli`, `triad-rs-runtime` (either order)
4. `triad-rs-http`, `triad-rs-store-postgres` (either order)
5. `triad-rs-web`
6. `cargo-triad` (independent; publish last so `cargo triad new --version` matches crates that are already on the registry)

```sh
# Dry runs: safe, upload nothing.
cargo publish --workspace --dry-run          # orders the crates itself
cargo publish -p triad-rs-core --dry-run     # or one at a time

# (uploads) The real thing, one crate at a time, waiting for the index between crates:
cargo login                                  # paste an API token; never commit it
cargo publish -p triad-rs-macros
cargo publish -p triad-rs-core
cargo publish -p triad-rs-cli
cargo publish -p triad-rs-runtime
cargo publish -p triad-rs-http
cargo publish -p triad-rs-store-postgres
cargo publish -p triad-rs-web
cargo publish -p cargo-triad
# or, in one go (cargo orders and waits): cargo publish --workspace
```

`cargo publish` also needs a clean git tree (or `--allow-dirty`), and a published version can
never be changed or deleted. It can only be yanked (`cargo yank --version 0.1.0 triad-rs-core`).

## The 0.2.0 release

Approved by Justin on 2026-12-04. Checked that day:

- On crates.io, the six 0.1.0 crates exist; `triad-rs-macros` and `triad-rs-web` were still free (404).
- `cargo publish --workspace --dry-run --locked` passed for all eight crates on `main`.

crates.io Trusted Publishing only works for crates that already exist, and two of the eight are
new. So 0.2.0 is published once by hand with an API token, and Trusted Publishing takes over
from the next release:

1. Tag 0.1.0 where it was built: `git tag -a v0.1.0 316463f -m "triad-rs 0.1.0" && git push origin v0.1.0`.
   The workflow at that commit only dry-runs. (Agent sessions here cannot push tags.)
2. **(uploads)** From a clean checkout of `main`: `cargo login`, then `cargo publish --workspace --locked`.
   Re-check the two new names first; a free name can be taken at any time.
3. Tag the release: `git tag -a v0.2.0 -m "triad-rs 0.2.0" && git push origin v0.2.0`. The tag
   runs the release workflow's dry run, which uploads nothing.
4. On crates.io, for each of the eight crates: Settings, Trusted Publishing, add GitHub with owner
   `justhamade`, repository `triad-rs`, workflow `release.yml`, environment `release`.
5. In GitHub, create the environment `release` with yourself as a required reviewer.
6. Revoke the API token on crates.io.
7. Enable the `publish` job in `.github/workflows/release.yml` (a separate PR). From then on a
   `v*` tag publishes after the `release` environment's reviewer approves.

## Owner decision checklist for 0.2.0 (#5)

The earlier release approval does not approve merging this branch or uploading
its new changes. Justin decides:

- [ ] Review the round-2 developer evaluation (`REPORT.md`, section I, in the eval
  workspace) and the branch's Postgres, projections/processes, idempotency/timers,
  migration compatibility and breaking-change evidence.
- [ ] Approve the exact PR/release commit and merge separately; confirm 0.2.0,
  release notes and migration guide, then authorize tags and manual uploads.
- [ ] Recheck ownership of all eight crate names and the dry run on that commit;
  publish the two new crates as part of the documented dependency order.
- [ ] Configure all eight Trusted Publishers and the protected `release`
  environment, verify the replacement publishing path, and revoke the API token.
  Enabling automation requires a separate reviewed PR: the commented publish job
  and its `if: false` stay disabled meanwhile.
- [ ] Decide whether to retain the round-1 billing app as a permanent repository,
  with a name and visibility (optional; not a release blocker).

## After the 0.1.0 release

The **source on this branch** defaults `cargo triad new` to a pinned crates.io version, and
`--version X.Y.Z` writes `=X.Y.Z`. The **published 0.1.0 binary does not**: it still writes a
git dependency and rejects `--version`. That gap closes when 0.2.0 is published. Until then the
[quickstart](quickstart.md#1-install-and-create-a-project) is the path that builds. The next release still needs an
explicit go-ahead; do not publish from a feature branch. Tag a release only when asked, for
example `git tag v0.1.1 && git push origin v0.1.1`.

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


## Release notes (prepared, not enabled)

Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/)
(see [CONTRIBUTING.md](../CONTRIBUTING.md#commit-messages)). CI lints them on
every push to `main` (`.github/workflows/commitlint.yml`,
`commitlint.config.mjs`).

[git-cliff](https://git-cliff.org) reads `cliff.toml` and writes `CHANGELOG.md`.
Until a release is tagged, the latest changes stay under **Unreleased**. Regenerate
with `git-cliff --unreleased -o CHANGELOG.md` (git-cliff 2.10 is enough). This is
**not wired to publish**: there is no workflow that creates a GitHub Release or
runs `git-cliff` on a tag. Tools such as [release-plz](https://release-plz.dev/)
or `cargo-release` can be added later; they must stay dry-run until Justin
approves a first tag and a crates.io publish.

## Verified

Run on 2026-12-03 with cargo 1.100.1:

- `cargo publish --workspace --dry-run --locked --allow-dirty` exits 0 and packages and verifies
  (builds from the packaged sources) all six crates, with no manifest warnings. Output ends each
  crate with `warning: aborting upload due to dry run`.
- `cargo package -p cargo-triad --list` includes the templates and the bundled skills.
- Dry runs do not check crate name ownership. Re-check the [Crate names](#crate-names)
  table immediately before the first real publish.
- **Not verified:** a real publish; crates.io Trusted Publishing; the `release.yml` workflow on
  GitHub.
