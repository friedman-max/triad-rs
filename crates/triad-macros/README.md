# triad-rs-macros

Derive macros for [triad-rs](https://docs.rs/triad-rs-core). Use them through `triad-rs-core`
(`use triad_core::prelude::*` brings in both derives); you do not need this crate as a direct
dependency.

- `#[derive(DomainError)]` with `#[triad(code = "...", http = 409, hint = "...")]` on each
  variant: implements `DomainError::code`, `ErrorCodes` (every `ErrorDecl`), and one constant
  per code (`TaskError::NOT_DONE`).
- `#[derive(Variants)]` on command and event enums: the serde wire name of each variant
  (`TaskEvent::COMPLETED`), `Variants::NAMES` and the variant docs, so declarations use
  constants instead of strings and a typo fails to compile.

License: MIT.
