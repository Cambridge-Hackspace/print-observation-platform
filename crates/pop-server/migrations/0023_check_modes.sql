-- How each check that can stop a print is set (#43): off, warn or block,
-- tower-wide (`bam_id` empty) and, where an admin says, for one printer.
-- A check with no tower-wide row is as crate::checks::default_mode says.
CREATE TABLE check_modes (
    kind    TEXT NOT NULL,
    -- The printer's BAM! id; '' for the tower-wide setting.
    bam_id  TEXT NOT NULL DEFAULT '',
    mode    TEXT NOT NULL CHECK (mode IN ('off', 'warn', 'block')),
    PRIMARY KEY (kind, bam_id)
) STRICT;
