//! Checksums of triad-rs's own SQL migrations.
//!
//! A file in this list has been released: it must not change or disappear. Add a new file,
//! then append it with:
//!
//! ```sh
//! TRIAD_UPDATE=1 cargo test -p triad-rs-store-postgres --test migrations
//! ```
//!
//! That command refuses to rewrite a checksum that is already listed, and it refuses to run
//! when `CI` is set. `scripts/check.sh` unsets `TRIAD_UPDATE`.
//!
//! The digest is SHA-256 of the raw file bytes. A checkout that rewrites line endings
//! (`core.autocrlf`) will not match. The list is sorted by file name.

use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

fn migrations_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations")
}

fn checksum_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations.sha256")
}

fn sql_files() -> Vec<PathBuf> {
    let mut files: Vec<_> = fs::read_dir(migrations_dir())
        .expect("read migrations dir")
        .map(|entry| entry.expect("migration entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "sql"))
        .collect();
    files.sort();
    files
}

fn sha256(path: &Path) -> String {
    let bytes = fs::read(path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn parse_list(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            let (hash, name) = line
                .split_once("  ")
                .unwrap_or_else(|| panic!("bad checksum line: {line}"));
            (hash.to_owned(), name.to_owned())
        })
        .collect()
}

#[test]
fn released_migrations_match_their_checksums() {
    let path = checksum_path();
    let listed = if path.exists() {
        parse_list(
            &fs::read_to_string(&path)
                .unwrap_or_else(|err| panic!("read {}: {err}", path.display())),
        )
    } else {
        Vec::new()
    };
    let current: Vec<(String, String)> = sql_files()
        .iter()
        .map(|file| {
            (
                sha256(file),
                file.file_name()
                    .expect("file name")
                    .to_string_lossy()
                    .into_owned(),
            )
        })
        .collect();

    let update = std::env::var_os("TRIAD_UPDATE").is_some();
    if update && std::env::var_os("CI").is_some() {
        panic!("TRIAD_UPDATE rewrites migration checksums and must not be set in CI");
    }

    let mut errors = Vec::new();
    for (hash, name) in &listed {
        match current
            .iter()
            .find(|(_, current_name)| current_name == name)
        {
            None => errors.push(format!(
                "{name} is in the checksum list but the file is gone"
            )),
            Some((current_hash, _)) if current_hash != hash => errors.push(format!(
                "{name} changed after it was released; add a new migration instead"
            )),
            Some(_) => {}
        }
    }
    let new_files: Vec<_> = current
        .iter()
        .filter(|(_, name)| !listed.iter().any(|(_, listed_name)| listed_name == name))
        .cloned()
        .collect();

    if update {
        if !errors.is_empty() {
            panic!(
                "TRIAD_UPDATE will not overwrite a released migration:\n{}",
                errors.join("\n")
            );
        }
        if new_files.is_empty() && path.exists() {
            return;
        }
        let mut ordered = current.clone();
        ordered.sort_by(|left, right| left.1.cmp(&right.1));
        let lines: Vec<_> = ordered
            .iter()
            .map(|(hash, name)| format!("{hash}  {name}"))
            .collect();
        let mut body = lines.join("\n");
        body.push('\n');
        fs::write(&path, body).unwrap_or_else(|err| panic!("write {}: {err}", path.display()));
        return;
    }

    for (_, name) in &new_files {
        errors.push(format!(
            "{name} is not in the checksum list; run TRIAD_UPDATE=1 cargo test -p triad-rs-store-postgres --test migrations"
        ));
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}
