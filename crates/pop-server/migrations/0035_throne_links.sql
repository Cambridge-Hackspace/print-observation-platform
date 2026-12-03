-- Linking requests to Throne (#82): an admin names the item on the space's
-- Throne wishlist each request is for. Throne's webhooks name an item but
-- carry no id, so the link is the item's exact name: one request per item.
ALTER TABLE filament_requests ADD COLUMN throne_item TEXT;
-- What the item costs, in cents, as the admin says it: the funding goal.
ALTER TABLE filament_requests ADD COLUMN goal_cents INTEGER CHECK (goal_cents > 0);
CREATE UNIQUE INDEX filament_requests_throne_item ON filament_requests (throne_item)
    WHERE throne_item IS NOT NULL;
