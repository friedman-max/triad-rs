-- Declared projections. The shared JSON table is created here. A projection that asks for
-- its own table is created by the runner the first time it runs, from the row type.
-- Progress (the checkpoint) lives in triad_projection_meta and is updated in the same
-- transaction as the rows. Set-aside events are per stream so one bad event does not stop
-- the others.

CREATE TABLE IF NOT EXISTS triad_projection_rows (
    projection  TEXT   NOT NULL,
    version     INT    NOT NULL,
    row_key     TEXT   NOT NULL,
    doc         JSONB  NOT NULL,
    position    BIGINT NOT NULL,
    PRIMARY KEY (projection, version, row_key)
);

CREATE TABLE IF NOT EXISTS triad_projection_meta (
    name         TEXT        NOT NULL,
    version      INT         NOT NULL,
    active       BOOLEAN     NOT NULL DEFAULT false,
    schema_hash  TEXT        NOT NULL,
    storage      TEXT        NOT NULL,
    holder       TEXT,
    position     BIGINT      NOT NULL DEFAULT 0,
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (name, version)
);

CREATE TABLE IF NOT EXISTS triad_projection_aside (
    projection      TEXT    NOT NULL,
    version         INT     NOT NULL,
    position        BIGINT  NOT NULL,
    aggregate       TEXT    NOT NULL,
    stream_id       TEXT    NOT NULL,
    event_id        TEXT    NOT NULL,
    event_type      TEXT    NOT NULL,
    schema_version  INT     NOT NULL,
    stream_version  BIGINT  NOT NULL,
    payload         JSONB   NOT NULL,
    actor           TEXT,
    tenant          TEXT,
    correlation_id  TEXT,
    causation_id    TEXT,
    message         TEXT    NOT NULL,
    status          TEXT    NOT NULL,
    PRIMARY KEY (projection, version, position)
);

CREATE INDEX IF NOT EXISTS triad_projection_aside_open
    ON triad_projection_aside (projection, version, aggregate, stream_id)
    WHERE status <> 'dropped';
