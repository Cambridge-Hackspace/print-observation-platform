-- Web push (#70): alerts on the phones members allowed them on.

-- POP's own key for signing what it pushes (VAPID, RFC 8292): made at
-- first need and kept, since every subscription is bound to it.
CREATE TABLE push_key (
    id    INTEGER PRIMARY KEY CHECK (id = 1),
    pkcs8 BLOB NOT NULL
) STRICT;

-- One per phone (or browser) that allowed alerts: the push service's
-- address for it, and its keys (RFC 8291).
CREATE TABLE push_subscriptions (
    id         INTEGER PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    endpoint   TEXT NOT NULL UNIQUE,
    p256dh     BLOB NOT NULL,
    auth       BLOB NOT NULL,
    created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX push_subscriptions_user ON push_subscriptions (user_id);
