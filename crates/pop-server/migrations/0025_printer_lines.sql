-- Waiting in line for a busy printer (#46): first come, first served. When
-- the printer is free, the first in line has their turn: the printer is held
-- for them until `turn_until`, and past it the next in line has theirs.
CREATE TABLE printer_lines (
    id          INTEGER PRIMARY KEY,
    -- The printer's BAM! id.
    printer     TEXT NOT NULL,
    user_id     INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    joined_at   INTEGER NOT NULL,
    -- Set when it is their turn; NULL while they wait.
    turn_until  INTEGER,
    UNIQUE (printer, user_id)
) STRICT;
CREATE INDEX printer_lines_order ON printer_lines (printer, id);
