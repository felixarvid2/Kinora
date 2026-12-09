-- A page of a grid continues after the last sort key and id
-- (`ItemQuery.after_id`) by comparing the sort as one row value, so no
-- term of the sort may be NULL: each nullable one is ordered as the
-- smallest value instead. SQLite already puts NULL first ascending and
-- last descending, which is where that value goes, so a library orders
-- the same as before.
--
-- The order indexes are rebuilt over the same expressions, or the page
-- would be sorted instead of read off the index (0013); the date added
-- index is unchanged, as `added_at` is never NULL and `id` follows it.
DROP INDEX media_items_title_order;
CREATE INDEX media_items_title_order ON media_items(
    library_id, kind, sort_title, COALESCE(year, -9223372036854775808)
);
DROP INDEX media_items_year_order;
CREATE INDEX media_items_year_order ON media_items(
    library_id, kind, COALESCE(year, -9223372036854775808), sort_title
);
DROP INDEX media_items_rating_order;
CREATE INDEX media_items_rating_order ON media_items(
    library_id, kind, COALESCE(rating, -1e300), sort_title
);
DROP INDEX media_items_number_order;
CREATE INDEX media_items_number_order ON media_items(
    library_id, kind,
    COALESCE(season_number, -9223372036854775808),
    COALESCE(disc_number, 1),
    COALESCE(episode_number, -9223372036854775808),
    COALESCE(track_number, -9223372036854775808),
    sort_title
);
