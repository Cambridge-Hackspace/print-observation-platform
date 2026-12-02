-- Binary G-code (#206): a print may be a .bgcode, as PrusaSlicer writes for
-- Prusa's newer printers. SQLite cannot change a CHECK, so the table is made
-- again with it, every row copied as it was.
CREATE TABLE prints_new (
    id          TEXT PRIMARY KEY,
    user_id     INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    filename    TEXT NOT NULL,
    format      TEXT NOT NULL CHECK (format IN ('gcode', 'gcode.3mf', 'bgcode')),
    bytes       INTEGER NOT NULL,
    sha256      TEXT NOT NULL,
    plates      TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    expires_at  INTEGER NOT NULL,
    expired_at  INTEGER,
    sending_at  INTEGER
) STRICT;
INSERT INTO prints_new (id, user_id, filename, format, bytes, sha256, plates, created_at,
                        expires_at, expired_at, sending_at)
    SELECT id, user_id, filename, format, bytes, sha256, plates, created_at, expires_at,
           expired_at, sending_at
    FROM prints;
DROP TABLE prints;
ALTER TABLE prints_new RENAME TO prints;
CREATE INDEX prints_user ON prints (user_id, expired_at);
CREATE INDEX prints_waiting ON prints (expires_at) WHERE expired_at IS NULL;
