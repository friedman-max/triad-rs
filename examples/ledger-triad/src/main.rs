//! `cargo run -q -p ledger-triad -- describe --json --no-schemas`
fn main() -> std::process::ExitCode {
    triad_cli::run(ledger::app(), std::env::args().skip(1))
}
