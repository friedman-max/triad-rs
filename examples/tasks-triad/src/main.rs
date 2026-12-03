//! `cargo run -q -p tasks-triad -- check`
fn main() -> std::process::ExitCode {
    triad_cli::run(tasks::app(), std::env::args().skip(1))
}
