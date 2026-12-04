#!/usr/bin/env python3
"""Reject a new triad-rs migration that is not safe for a rolling upgrade.

A new file under crates/triad-store-postgres/migrations/ may add tables, columns
and indexes. DROP, RENAME, ALTER COLUMN ... TYPE and UPDATE ... payload are
refused unless the file carries this comment, which marks the second release of
a two-release removal (see CONTRIBUTING.md):

    -- triad-migration: reviewed

Migrations that already existed when this check was added are the baseline.
The checksum test refuses edits to them; this script does not re-judge their
SQL. Every later file is checked, including after its checksum is recorded.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
MIGRATIONS = ROOT / "crates" / "triad-store-postgres" / "migrations"
MARKER = "-- triad-migration: reviewed"

# Files present when the additive check landed. Do not add new names here.
BASELINE = {
    "20261203000001_triad_store.sql",
    "20261203000002_outbox_claim.sql",
    "20261203000003_event_log.sql",
    "20261203000004_followers.sql",
    "20261204000005_event_ids_and_outbox.sql",
    "20261204000006_log_notify.sql",
}

# (pattern, label). Applied to SQL with comments removed, one statement at a time.
# `COLUMN` is optional in `ALTER [COLUMN] name TYPE`.
PATTERNS = (
    (re.compile(r"\bDROP\b", re.I), "DROP"),
    (re.compile(r"\bRENAME\b", re.I), "RENAME"),
    (re.compile(r"\bALTER\s+(?:COLUMN\s+)?\S+\s+TYPE\b", re.I), "ALTER ... TYPE"),
    (re.compile(r"\bSET\s+NOT\s+NULL\b", re.I), "SET NOT NULL"),
    (re.compile(r"\bDELETE\s+FROM\b", re.I), "DELETE"),
    (re.compile(r"\bTRUNCATE\b", re.I), "TRUNCATE"),
    (re.compile(r"\bUPDATE\b.*\bpayload\b", re.I | re.S), "UPDATE ... payload"),
    (re.compile(r"\bCREATE\s+UNIQUE\s+INDEX\b", re.I), "CREATE UNIQUE INDEX"),
    (re.compile(r"\bADD\s+CONSTRAINT\b", re.I), "ADD CONSTRAINT"),
)


def strip_comments(sql: str) -> str:
    sql = re.sub(r"/\*.*?\*/", " ", sql, flags=re.S)
    return re.sub(r"--.*?$", " ", sql, flags=re.M)


def add_column_not_null_without_default(statement: str) -> bool:
    """`ADD COLUMN ... NOT NULL` with no `DEFAULT` rejects the previous release's inserts."""
    if re.search(r"\bADD\s+COLUMN\b", statement, re.I) is None:
        return False
    if re.search(r"\bNOT\s+NULL\b", statement, re.I) is None:
        return False
    return re.search(r"\bDEFAULT\b", statement, re.I) is None


def violations(sql: str) -> list[str]:
    """Names of forbidden constructs in `sql`, comments ignored."""
    body = strip_comments(sql)
    found: list[str] = []
    for statement in body.split(";"):
        for pattern, label in PATTERNS:
            if pattern.search(statement) and label not in found:
                found.append(label)
        if add_column_not_null_without_default(statement) and "ADD COLUMN NOT NULL" not in found:
            found.append("ADD COLUMN NOT NULL")
    return found


def self_test() -> None:
    assert violations("ALTER TABLE t DROP COLUMN c") == ["DROP"]
    assert violations("DROP TRIGGER IF EXISTS t ON triad_log") == ["DROP"]
    assert violations("ALTER TABLE t RENAME COLUMN a TO b") == ["RENAME"]
    assert violations("ALTER TABLE t ALTER COLUMN a TYPE text") == ["ALTER ... TYPE"]
    assert violations("ALTER TABLE triad_events ALTER payload TYPE text") == ["ALTER ... TYPE"]
    assert violations("ALTER TABLE t ALTER COLUMN x SET NOT NULL") == ["SET NOT NULL"]
    assert violations("DELETE FROM triad_log") == ["DELETE"]
    assert violations("TRUNCATE triad_outbox") == ["TRUNCATE"]
    assert violations("ALTER TABLE t ADD COLUMN x INT NOT NULL") == ["ADD COLUMN NOT NULL"]
    assert violations("ALTER TABLE t ADD COLUMN IF NOT EXISTS x INT NOT NULL DEFAULT 0") == []
    assert violations("UPDATE triad_events SET payload = '{}'") == ["UPDATE ... payload"]
    assert violations("ALTER TABLE t ADD COLUMN IF NOT EXISTS a INT") == []
    assert violations("CREATE TABLE t (a INT NOT NULL)") == []
    assert violations("CREATE INDEX IF NOT EXISTS i ON t (a)") == []
    assert violations("CREATE UNIQUE INDEX u ON t (a)") == ["CREATE UNIQUE INDEX"]
    assert violations("ALTER TABLE t ADD CONSTRAINT c CHECK (a > 0)") == ["ADD CONSTRAINT"]
    assert violations("-- DROP TABLE t\nCREATE TABLE t (a INT)") == []
    assert violations("/* RENAME */ CREATE TABLE t (a INT)") == []
    # The marker is a comment, so it does not itself count as SQL.
    assert MARKER.startswith("-- ")


def check() -> list[str]:
    errors = []
    files = sorted(MIGRATIONS.glob("*.sql"))
    if not files:
        return [f"no migrations found in {MIGRATIONS}"]
    for path in files:
        name = path.name
        text = path.read_text()
        if MARKER in text or name in BASELINE:
            continue
        found = violations(text)
        if found:
            errors.append(
                f"{path.relative_to(ROOT)}: non-additive SQL ({', '.join(found)}). "
                "Add a new forward-only migration, or, for the second release of a "
                f"two-release removal, put `{MARKER}` in the file after review."
            )
    return errors


def main() -> int:
    self_test()
    errors = check()
    if errors:
        print("\n".join(errors), file=sys.stderr)
        return 1
    print(f"migration SQL is additive ({len(list(MIGRATIONS.glob('*.sql')))} files)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
