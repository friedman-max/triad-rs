//! `cargo run -q -p bank-triad -- describe --json --no-schemas`
fn main() -> std::process::ExitCode {
    triad_cli::run(bank::app(), std::env::args().skip(1))
}
