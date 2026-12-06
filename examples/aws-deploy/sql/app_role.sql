-- Application role for bank-server. Run once, as the RDS master user, after
-- migrate() has created the tables. Terraform does not apply this file.
-- Tasks keep using the master secret until DATABASE_PASSWORD is switched to
-- this role's secret. Migrations stay on the master user: this role has no
-- privilege on triad_schema_migrations.
--
-- Replace the password out of band. Do not commit a real one.
-- Stored events are never rewritten (ADR 0004): no UPDATE or DELETE on
-- triad_events or triad_log.

CREATE ROLE triad_app LOGIN PASSWORD 'replace-me';

GRANT CONNECT ON DATABASE triad TO triad_app;
GRANT USAGE ON SCHEMA public TO triad_app;

GRANT SELECT, INSERT ON TABLE triad_events, triad_log TO triad_app;

GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE triad_outbox TO triad_app;
GRANT SELECT, INSERT, UPDATE ON TABLE
  triad_states,
  triad_checkpoints,
  triad_timers,
  triad_idempotency
TO triad_app;

-- The projection runner is in the same process as the server.
GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE
  triad_projection_meta,
  triad_projection_rows,
  triad_projection_aside
TO triad_app;

GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO triad_app;
