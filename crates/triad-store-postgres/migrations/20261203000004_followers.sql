-- Checkpoints for projections and policy runners, command idempotency, and durable timers.
-- `due_ms` and `claimed_until_ms` are the caller's clock (milliseconds), not `now()`.
CREATE TABLE IF NOT EXISTS triad_checkpoints (
    name        TEXT        PRIMARY KEY,
    position    BIGINT      NOT NULL,
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS triad_idempotency (
    aggregate    TEXT   NOT NULL,
    stream_id    TEXT   NOT NULL,
    idem_key     TEXT   NOT NULL,
    fingerprint  TEXT   NOT NULL,
    version      BIGINT NOT NULL,
    events       JSONB  NOT NULL,
    state        JSONB  NOT NULL,
    PRIMARY KEY (aggregate, stream_id, idem_key)
);

CREATE TABLE IF NOT EXISTS triad_timers (
    id                TEXT    PRIMARY KEY,
    due_ms            BIGINT  NOT NULL,
    aggregate         TEXT    NOT NULL,
    stream_id         TEXT    NOT NULL,
    command           JSONB   NOT NULL,
    claimed_until_ms  BIGINT,
    completed         BOOLEAN NOT NULL DEFAULT false
);

CREATE INDEX IF NOT EXISTS triad_timers_due
    ON triad_timers (due_ms)
    WHERE NOT completed;
