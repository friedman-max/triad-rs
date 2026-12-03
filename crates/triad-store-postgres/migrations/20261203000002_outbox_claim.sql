-- Relay lease: `pending_outbox` claims rows until `claimed_until`, so several relays (one per
-- service replica) do not publish the same rows at the same time. A relay that crashes before
-- marking leaves the rows claimable again after the lease (at-least-once).
ALTER TABLE triad_outbox ADD COLUMN IF NOT EXISTS claimed_until TIMESTAMPTZ;
