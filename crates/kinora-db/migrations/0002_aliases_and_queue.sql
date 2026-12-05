-- Names an item was known by before metadata or the user renamed it.
-- Scans match newly found files against these too, so a renamed show keeps
-- collecting its episodes instead of spawning a duplicate.
CREATE TABLE item_aliases (
    item_id INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    alias   TEXT NOT NULL COLLATE NOCASE,
    year    INTEGER,
    PRIMARY KEY (item_id, alias)
);
CREATE INDEX item_aliases_alias ON item_aliases(alias);

-- When matching last ran for an item, so failed lookups are not retried on
-- every scan (a manual refresh still retries).
ALTER TABLE media_items ADD COLUMN match_attempted_at INTEGER;
