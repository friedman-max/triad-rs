-- The stream list asks for the next stream id, then that id's latest log row.
-- (aggregate, stream_id) already exists. position lets the latest-row lookup stop
-- at one index entry. Additive. The previous release never reads this index,
-- and creating it does not change a row the previous release writes.

CREATE INDEX IF NOT EXISTS triad_log_aggregate_stream_position
    ON triad_log (aggregate, stream_id, position DESC);
