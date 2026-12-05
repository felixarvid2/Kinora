-- Size and modification time of the NFO file last applied to an item, so an
-- unchanged NFO is not applied again on every scan.
ALTER TABLE media_items ADD COLUMN nfo_signature TEXT;
