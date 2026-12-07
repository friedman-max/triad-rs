//! The browser suite (`e2e/*.test.js`) under Playwright's headless Chromium, against the
//! `bank-web` binary cargo built for this test.
//!
//! Ignored by default: it needs Node 20+ and Chromium (`npx playwright install chromium`).
//!
//! ```text
//! cargo test -p bank-web --test browser -- --ignored
//! ```
//!
//! Videos and traces land in `$BANK_WEB_ARTIFACTS` (default `<tmp>/bank-web-artifacts`).

use std::path::Path;
use std::process::Command;

#[test]
#[ignore = "needs Node and Playwright's Chromium; run with --ignored (see e2e/run.sh)"]
fn the_browser_suite_passes() {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("e2e/run.sh");
    let status = Command::new("bash")
        .arg(&script)
        .env("BANK_WEB_BIN", env!("CARGO_BIN_EXE_bank-web"))
        .status()
        .unwrap_or_else(|e| panic!("cannot run {}: {e}", script.display()));
    assert!(
        status.success(),
        "{} failed ({status}); see its output above",
        script.display()
    );
}
