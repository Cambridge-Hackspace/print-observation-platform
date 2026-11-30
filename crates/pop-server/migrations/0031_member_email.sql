-- Email to members, when POP runs without CS:S (#70). A member gives POP
-- their address, and it is used only once they confirm it from the link POP
-- sends there. With CS:S's relay, none of this is kept.
CREATE TABLE member_emails (
    user_id          INTEGER PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    address          TEXT NOT NULL,
    -- Set once the member has followed the link.
    confirmed_at     INTEGER,
    -- The link's token, hashed, while it waits to be followed.
    token_sha256     TEXT,
    token_expires_at INTEGER,
    -- When POP last sent a link, so a member can't have it sent anywhere
    -- over and over.
    asked_at         INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX member_emails_token ON member_emails (token_sha256);

-- Which kinds of message a member wants by email. A kind not chosen yet is
-- wanted.
CREATE TABLE message_choices (
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind    TEXT NOT NULL,
    wanted  INTEGER NOT NULL CHECK (wanted IN (0, 1)),
    PRIMARY KEY (user_id, kind)
) STRICT;
