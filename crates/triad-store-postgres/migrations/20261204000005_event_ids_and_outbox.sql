-- Event ids become UUIDv7 and unique (issue 6). Before 0.2 an id was only unique within one
-- process, so two replicas could in principle produce the same one. Rows written before
-- migration 3 have an empty id; give them one. Duplicates keep the id on their first row and
-- get a new random id on the others. (Event ids are matched between triad_events and
-- triad_log only by convention; a re-assigned duplicate is the only case where they differ.)
UPDATE triad_events SET event_id = gen_random_uuid()::text WHERE event_id = '';

UPDATE triad_events SET event_id = gen_random_uuid()::text
WHERE ctid IN (
    SELECT ctid FROM (
        SELECT ctid, row_number() OVER (PARTITION BY event_id ORDER BY recorded_at, version) AS n
        FROM triad_events
    ) ranked WHERE n > 1
);

UPDATE triad_log SET event_id = gen_random_uuid()::text
WHERE position IN (
    SELECT position FROM (
        SELECT position, row_number() OVER (PARTITION BY event_id ORDER BY position) AS n
        FROM triad_log
    ) ranked WHERE n > 1
);

CREATE UNIQUE INDEX IF NOT EXISTS triad_events_event_id ON triad_events (event_id);
CREATE UNIQUE INDEX IF NOT EXISTS triad_log_event_id ON triad_log (event_id);

-- The outbox points at the global log instead of storing the payload a third time. Rows from
-- before this migration keep their payload; pending_outbox reads whichever is present.
ALTER TABLE triad_outbox ADD COLUMN IF NOT EXISTS log_position BIGINT;
ALTER TABLE triad_outbox ALTER COLUMN payload DROP NOT NULL;

-- PostgresStore::prune_published_outbox deletes published rows by age.
CREATE INDEX IF NOT EXISTS triad_outbox_published
    ON triad_outbox (published_at)
    WHERE published_at IS NOT NULL;
