-- Prints sent to printers (#45): who sent what, where and when. A print sent
-- leaves the waiting list; this is what is left of it.
CREATE TABLE sends (
    id           INTEGER PRIMARY KEY,
    user_id      INTEGER REFERENCES users (id) ON DELETE SET NULL,
    -- Its owner's name then, for a history that outlives the account.
    owner_name   TEXT NOT NULL,
    -- The printer's BAM! id, and its name then.
    printer      TEXT NOT NULL,
    printer_name TEXT NOT NULL,
    -- As uploaded, and as the printer was given it.
    filename     TEXT NOT NULL,
    sent_as      TEXT NOT NULL,
    plate        INTEGER NOT NULL,
    sha256       TEXT NOT NULL,
    sent_at      INTEGER NOT NULL,
    -- The member carried on past a warning (#43).
    past_warnings INTEGER NOT NULL DEFAULT 0 CHECK (past_warnings IN (0, 1))
) STRICT;
CREATE INDEX sends_printer ON sends (printer, sent_at);

-- A print being sent, so it is sent once: set while it goes, cleared if it
-- does not. One left by a POP stopped mid-send is taken as free after ten
-- minutes.
ALTER TABLE prints ADD COLUMN sending_at INTEGER;
