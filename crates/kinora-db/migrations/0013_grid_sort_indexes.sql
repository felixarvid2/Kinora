-- A single library's grid, one kind at a time, reads its pages in date
-- added, rating or episode order straight off an index, as it already does
-- in title and year order (0011); otherwise SQLite sorts every matching
-- row for each page. Every term rises in the sort's own direction, so one
-- index serves both directions, read forwards or backwards.
CREATE INDEX media_items_added_order ON media_items(library_id, kind, added_at);
CREATE INDEX media_items_rating_order ON media_items(library_id, kind, rating, sort_title);
-- The query orders by COALESCE(i.disc_number, 1), so the index has to use
-- the same expression.
CREATE INDEX media_items_number_order ON media_items(
    library_id, kind, season_number, COALESCE(disc_number, 1), episode_number, track_number, sort_title
);
