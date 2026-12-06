-- Indexes for the dev dashboard: a stream list and a filtered log.
-- Additive. The previous release never reads these indexes, and creating them does not
-- change a row the previous release writes.

CREATE INDEX IF NOT EXISTS triad_log_aggregate_stream
    ON triad_log (aggregate, stream_id);

CREATE INDEX IF NOT EXISTS triad_log_event_type
    ON triad_log (event_type);

CREATE INDEX IF NOT EXISTS triad_log_recorded_at
    ON triad_log (recorded_at);

CREATE INDEX IF NOT EXISTS triad_log_correlation
    ON triad_log (correlation_id)
    WHERE correlation_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS triad_log_causation
    ON triad_log (causation_id)
    WHERE causation_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS triad_log_event_id
    ON triad_log (event_id);
