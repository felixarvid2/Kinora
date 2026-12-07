-- A library grid sorted by date added, rating or episode order had no index
-- for its sort, so SQLite sorted every matching item for each page. Each
-- index lists the sort's tie-breakers in order (the item id is the rowid,
-- which every index ends with), and the grid's ORDER BY follows one
-- direction throughout, so a single index serves ascending and descending
-- pages by being read forwards or backwards.
CREATE INDEX media_items_added_order ON media_items(library_id, kind, added_at);
CREATE INDEX media_items_rating_order ON media_items(library_id, kind, rating, sort_title);
CREATE INDEX media_items_number_order ON media_items(
    library_id, kind, season_number, COALESCE(disc_number, 1), episode_number, track_number, sort_title
);
