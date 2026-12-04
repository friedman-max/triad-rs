-- Table used by every implementation except triad-rs (which uses its own store tables).
CREATE TABLE IF NOT EXISTS bench_tasks (
    id      TEXT PRIMARY KEY,
    title   TEXT NOT NULL,
    status  TEXT NOT NULL,
    version INTEGER NOT NULL
);
