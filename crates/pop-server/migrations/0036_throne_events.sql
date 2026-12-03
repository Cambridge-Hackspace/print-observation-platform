-- Throne's webhooks (#83): every event, recorded before it is acted on, so
-- a repeat of one changes nothing and an answer goes back in time.
CREATE TABLE throne_events (
    -- Throne's own id for the delivery: a repeat is the same one.
    event_id    TEXT PRIMARY KEY,
    event_type  TEXT NOT NULL,
    item_name   TEXT,
    -- In cents: a contribution's amount, or a gift's price.
    cents       INTEGER,
    currency    TEXT,
    received_at INTEGER NOT NULL,
    -- The request it went to, once one matched (#84 shows those that
    -- don't).
    request_id  INTEGER REFERENCES filament_requests (id) ON DELETE SET NULL,
    -- The body as Throne signed it.
    body        TEXT NOT NULL
) STRICT;
CREATE INDEX throne_events_unmatched ON throne_events (received_at) WHERE request_id IS NULL;

-- What a request has had chipped in, and when it was fully funded.
ALTER TABLE filament_requests ADD COLUMN raised_cents INTEGER NOT NULL DEFAULT 0;
ALTER TABLE filament_requests ADD COLUMN currency TEXT;
ALTER TABLE filament_requests ADD COLUMN funded_at INTEGER;
