-- Editing guides (#74): a published guide keeps what members see in live_*
-- while its title and body are edited. Publishing copies the edit there;
-- taking it back to a draft clears them. status is 'published' exactly when
-- live_body is set.
ALTER TABLE guides ADD COLUMN live_title TEXT;
ALTER TABLE guides ADD COLUMN live_body TEXT;
UPDATE guides SET live_title = title, live_body = body WHERE status = 'published';
