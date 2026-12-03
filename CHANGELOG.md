# Changelog

All notable changes to triad-rs are documented here. This file is generated
by [git-cliff](https://git-cliff.org) from Conventional Commits. It is not
published automatically.
## [Unreleased]

### Bug Fixes

- **cargo-triad:** Correct the default-source e2e test


### Build

- **docker:** Add a distroless image and Compose stack for the bank example

- Include the root LICENSE when packaging each crate


### CI

- Add docs, Postgres and Ministack smoke jobs to the check workflow

- Add a Conventional Commits check and git-cliff changelog config


### Documentation

- Add the install-first guides, tutorial, discovery and migration

- Add the MIT license, matching TriadJS

- Install from the default branch; drop the docs-examples caveat

- Refresh CHANGELOG.md for the latest conventional commits


### Features

- **runtime:** Add async Store port, MemoryStore and fail-closed Runtime

- **store-postgres:** Add Postgres store with events, state rows and an outbox

- **http:** Add axum routes and problem+json errors for aggregates

- **examples:** Add bank-server, local-ministack and the tasks tutorial app

- **aws-deploy:** Add Terraform for ECS Fargate, RDS, ALB, SQS and S3

- **cargo-triad:** Add the cargo triad installable subcommand

- **plugin:** Add the Claude Code plugin with skills and slash commands


### Miscellaneous

- Add publish-ready crate metadata and a dry-run-only release workflow

- Set the workspace version to 0.1.0


### Refactor

- Rename crates to triad-rs-* so they can be published ([breaking])


### Testing

- **cargo-triad:** Expect package= in generated path dependencies


