-- Using filament when a print is sent (#78).

-- The spool on each printer, by BAM! id: the last one a print was sent
-- from there, offered first the next time.
CREATE TABLE printer_spools (
    printer TEXT PRIMARY KEY,
    spool   TEXT NOT NULL,
    at      INTEGER NOT NULL
) STRICT;

-- The spool a print was sent from, and what it took. `spool_grams` is what
-- the slicer said it uses, rounded up; `spool_owed` is set while BAM! has
-- not taken it yet (it could not be reached), so POP takes it once it can.
ALTER TABLE sends ADD COLUMN spool TEXT;
ALTER TABLE sends ADD COLUMN spool_grams INTEGER;
ALTER TABLE sends ADD COLUMN spool_owed INTEGER NOT NULL DEFAULT 0 CHECK (spool_owed IN (0, 1));
CREATE INDEX sends_spool_owed ON sends (spool_owed) WHERE spool_owed = 1;
