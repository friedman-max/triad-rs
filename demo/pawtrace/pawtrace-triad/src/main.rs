//! `cargo triad -p pawtrace-triad describe --json --no-schemas`
fn main() -> std::process::ExitCode {
    triad_cli::run(pawtrace::app(), std::env::args().skip(1))
}
