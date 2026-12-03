-- Requesting a color (#81): what members ask the space to buy together,
-- and who wants it too.

CREATE TABLE filament_requests (
    id          INTEGER PRIMARY KEY,
    material    TEXT NOT NULL,
    color       TEXT NOT NULL,
    note        TEXT NOT NULL DEFAULT '',
    -- Who asked, and their name then, for a list that outlives the account.
    user_id     INTEGER REFERENCES users (id) ON DELETE SET NULL,
    asked_by    TEXT NOT NULL,
    asked_at    INTEGER NOT NULL
) STRICT;

-- One per member backing a request; the one who asked backs it too.
CREATE TABLE filament_request_supporters (
    request_id  INTEGER NOT NULL REFERENCES filament_requests (id) ON DELETE CASCADE,
    user_id     INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    at          INTEGER NOT NULL,
    PRIMARY KEY (request_id, user_id)
) STRICT;
