-- "Tell me when it's done" (#62): a print's owner asked for a personal
-- message (#70) when it finishes or needs a hand. Set on the waiting print,
-- carried onto its send.
ALTER TABLE prints ADD COLUMN tell_me INTEGER NOT NULL DEFAULT 0 CHECK (tell_me IN (0, 1));
ALTER TABLE sends ADD COLUMN tell_me INTEGER NOT NULL DEFAULT 0 CHECK (tell_me IN (0, 1));
