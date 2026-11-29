-- Which printer models a slicer's name for a model is (#24): slicers name
-- the same printer differently ("ENDER3V2", "Creality Ender-3 V2"), and BAM!
-- names it as the space does. Each row is an admin's word that a file sliced
-- for `file_model` runs on a printer whose model is `printer_model`.
--
-- Matched as crate::models::canonical writes them, which is what the
-- `canonical_` columns hold, so one alias is not entered twice in two
-- spellings.
CREATE TABLE model_aliases (
    id                       INTEGER PRIMARY KEY,
    file_model               TEXT NOT NULL,
    printer_model            TEXT NOT NULL,
    canonical_file_model     TEXT NOT NULL,
    canonical_printer_model  TEXT NOT NULL,
    created_at               INTEGER NOT NULL,
    UNIQUE (canonical_file_model, canonical_printer_model)
) STRICT;
