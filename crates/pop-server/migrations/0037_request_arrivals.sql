-- From funded to on the shelf (#85): when a request was ordered, when it
-- came, and the spool it came as, by its BAM! id.
ALTER TABLE filament_requests ADD COLUMN ordered_at INTEGER;
ALTER TABLE filament_requests ADD COLUMN received_at INTEGER;
ALTER TABLE filament_requests ADD COLUMN received_spool TEXT;
