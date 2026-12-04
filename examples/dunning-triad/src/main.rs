//! `cargo triad -p dunning-triad check`
fn main() -> std::process::ExitCode {
    triad_cli::run(dunning::app(), std::env::args().skip(1))
}
