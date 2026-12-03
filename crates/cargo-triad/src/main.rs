//! `cargo-triad`: the `cargo triad` external subcommand.
fn main() -> std::process::ExitCode {
    cargo_triad::run(std::env::args().skip(1).collect())
}
