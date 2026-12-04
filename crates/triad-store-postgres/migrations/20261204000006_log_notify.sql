-- Wake LISTEN 'triad_log' readers once per statement that appends to the global log.
-- NOTIFY is delivered on commit, and identical notifications in one transaction are merged.
-- A notification is only a hint: readers always catch up with read_all from their cursor.
CREATE OR REPLACE FUNCTION triad_log_notify() RETURNS trigger AS $$
BEGIN
  PERFORM pg_notify('triad_log', '');
  RETURN NULL;
END;
$$ LANGUAGE plpgsql;

DROP TRIGGER IF EXISTS triad_log_notify ON triad_log;
CREATE TRIGGER triad_log_notify
  AFTER INSERT ON triad_log
  FOR EACH STATEMENT EXECUTE FUNCTION triad_log_notify();
