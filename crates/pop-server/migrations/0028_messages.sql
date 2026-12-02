-- Personal messages to a member (#70), kept until CS:S's relay has them.
-- A message names the member by account only: who they are at CS:S is read
-- from user_identities when it is handed over, and where it goes is CS:S's
-- to know. POP keeps no address.
CREATE TABLE messages (
    id          INTEGER PRIMARY KEY,
    user_id     INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind        TEXT NOT NULL,
    title       TEXT NOT NULL,
    body        TEXT,
    urgency     TEXT NOT NULL CHECK (urgency IN ('normal', 'high')),
    -- One message per event, however often it is noticed.
    dedupe_key  TEXT NOT NULL UNIQUE,
    created_at  INTEGER NOT NULL,
    attempts    INTEGER NOT NULL DEFAULT 0,
    -- When to hand it over next; unset once it is handed over or given up.
    next_at     INTEGER,
    sent_at     INTEGER,
    -- Why it was given up on, if it was.
    failed      TEXT,
    last_error  TEXT
) STRICT;
CREATE INDEX messages_due ON messages (next_at) WHERE next_at IS NOT NULL;
