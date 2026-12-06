-- A library grid lists one library's items of one kind, sorted by title or
-- year, a page at a time. With these the page comes straight off the index
-- instead of every matching row being sorted for each page.
CREATE INDEX media_items_title_order ON media_items(library_id, kind, sort_title, year);
CREATE INDEX media_items_year_order ON media_items(library_id, kind, year, sort_title);
