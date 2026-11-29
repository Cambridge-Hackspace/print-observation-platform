-- What is on each printer's bed (#36). Printers report a print done, but
-- none can see its bed: a finished print is on the bed until someone says
-- it is cleared (#47). One row per printer that has had a print POP saw.
--
-- `cleared_at` NULL: the print named is on the bed. Set: it was cleared
-- then, by `cleared_by`, and the row stays so that a printer still saying
-- that print is done (as Moonraker and Bambu printers do until the next
-- print) does not put it back on the bed.
CREATE TABLE printer_beds (
    bam_id      TEXT PRIMARY KEY NOT NULL,
    -- The print, as its driver named it; NULL when it did not say.
    job_name    TEXT,
    -- Whose, when POP sent it (#45).
    job_owner   TEXT,
    -- When POP first saw it on the bed.
    since       INTEGER NOT NULL,
    cleared_at  INTEGER,
    cleared_by  TEXT
) STRICT;
