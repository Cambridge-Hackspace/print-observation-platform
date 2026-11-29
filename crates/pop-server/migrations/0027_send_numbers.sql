-- Today's numbers (#88): what each print sent weighed, as its file said, and
-- whether its printer stopped for a hand while on it.
ALTER TABLE sends ADD COLUMN grams REAL;
ALTER TABLE sends ADD COLUMN needed_hand INTEGER NOT NULL DEFAULT 0 CHECK (needed_hand IN (0, 1));
