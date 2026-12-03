-- Schema version, identity and causation on event-sourced rows, plus a global log that also
-- contains state-stored events (those are not replayed from triad_events). Existing rows are
-- schema version 1, which is what every event written before this migration was.
ALTER TABLE triad_events ADD COLUMN IF NOT EXISTS schema_version INTEGER NOT NULL DEFAULT 1;
ALTER TABLE triad_events ADD COLUMN IF NOT EXISTS event_id TEXT NOT NULL DEFAULT '';
ALTER TABLE triad_events ADD COLUMN IF NOT EXISTS actor TEXT;
ALTER TABLE triad_events ADD COLUMN IF NOT EXISTS tenant TEXT;
ALTER TABLE triad_events ADD COLUMN IF NOT EXISTS correlation_id TEXT;
ALTER TABLE triad_events ADD COLUMN IF NOT EXISTS causation_id TEXT;

CREATE TABLE IF NOT EXISTS triad_log (
    position        BIGSERIAL   PRIMARY KEY,
    event_id        TEXT        NOT NULL,
    aggregate       TEXT        NOT NULL,
    stream_id       TEXT        NOT NULL,
    stream_version  BIGINT      NOT NULL,
    schema_version  INTEGER     NOT NULL,
    event_type      TEXT        NOT NULL,
    payload         JSONB       NOT NULL,
    actor           TEXT,
    tenant          TEXT,
    correlation_id  TEXT,
    causation_id    TEXT,
    recorded_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);
