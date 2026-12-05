-- Collections from a metadata provider (film series such as TMDB's
-- "belongs_to_collection"). A provider collection the user deletes is
-- hidden instead, so the next metadata refresh does not bring it back.
ALTER TABLE collections ADD COLUMN provider TEXT;
ALTER TABLE collections ADD COLUMN external_id TEXT;
ALTER TABLE collections ADD COLUMN hidden INTEGER NOT NULL DEFAULT 0;
CREATE UNIQUE INDEX collections_provider ON collections(provider, external_id) WHERE provider IS NOT NULL;
