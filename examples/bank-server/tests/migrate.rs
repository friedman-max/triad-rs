//! `bank-server migrate` must not succeed when there is no database.

#[test]
fn migrate_requires_database_url() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_bank-server"))
        .arg("migrate")
        .env_remove("DATABASE_URL")
        .output()
        .expect("spawn bank-server");
    assert!(
        !output.status.success(),
        "migrate without DATABASE_URL should fail"
    );
    let err = String::from_utf8_lossy(&output.stderr);
    assert!(
        err.contains("DATABASE_URL"),
        "stderr should name DATABASE_URL, got {err}"
    );
}

#[test]
fn migrate_rejects_an_empty_database_url() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_bank-server"))
        .arg("migrate")
        .env("DATABASE_URL", "")
        .output()
        .expect("spawn bank-server");
    assert!(!output.status.success());
    let err = String::from_utf8_lossy(&output.stderr);
    assert!(
        err.contains("DATABASE_URL"),
        "stderr should name DATABASE_URL, got {err}"
    );
}
