# cargo-triad

`cargo triad` scaffolds a triad-rs project and runs its model gate.

Published today (crates.io 0.1.0):

```sh
cargo install cargo-triad
cargo triad new my-app
```

That release's `new` writes a git dependency and has no `add`, `dev` or `--with`. `cargo triad add` exits 2 with an unknown-command error (the line is in the repository quickstart). Replace the git dependencies with `version = "=0.1.0"` before `cargo triad check`.

Unreleased (0.2.0), the code in this repository. The repository is private; the fetch needs read access. The libraries have to come from git too. A project pinned to 0.1.0 cannot compile `add` (`Variants` is not in that crate).

```sh
cargo install --git https://github.com/justhamade/triad-rs cargo-triad
cargo triad new my-app --git https://github.com/justhamade/triad-rs
cd my-app
cargo triad add aggregate Invoice
cargo triad check --strict
```

`new` with no `--git` pins `=0.2.0`, which is not on crates.io yet.

License: MIT.
