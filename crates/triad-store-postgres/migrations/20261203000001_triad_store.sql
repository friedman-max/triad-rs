-- triad-store-postgres schema. Applied by `PostgresStore::migrate()` (sqlx migrations).
-- Event-sourced aggregates: one row per event; (aggregate, stream_id, version) is the
-- optimistic-concurrency guard.
CREATE TABLE IF NOT EXISTS triad_events (
    aggregate   TEXT        NOT NULL,
    stream_id   TEXT        NOT NULL,
    version     BIGINT      NOT NULL CHECK (version > 0),
    event_type  TEXT        NOT NULL,
    payload     JSONB       NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (aggregate, stream_id, version)
);

-- State-stored aggregates: one row per instance; `version` counts saves.
CREATE TABLE IF NOT EXISTS triad_states (
    aggregate  TEXT        NOT NULL,
    stream_id  TEXT        NOT NULL,
    version    BIGINT      NOT NULL CHECK (version > 0),
    state      JSONB       NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (aggregate, stream_id)
);

-- Transactional outbox: written in the same transaction as the change; a relay publishes
-- pending rows (at-least-once) and sets published_at.
CREATE TABLE IF NOT EXISTS triad_outbox (
    id           BIGSERIAL   PRIMARY KEY,
    aggregate    TEXT        NOT NULL,
    stream_id    TEXT        NOT NULL,
    version      BIGINT      NOT NULL,
    event_type   TEXT        NOT NULL,
    payload      JSONB       NOT NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    published_at TIMESTAMPTZ
);

CREATE INDEX IF NOT EXISTS triad_outbox_pending ON triad_outbox (id) WHERE published_at IS NULL;
