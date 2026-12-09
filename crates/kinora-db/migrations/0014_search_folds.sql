-- Search ignores case and diacritics. The FTS5 tokenizer
-- (`unicode61 remove_diacritics 2`) folds accented Latin letters itself
-- (`Amélie` by `amelie`), but `æ`, `ø`, `ß`, `þ`, `ð`, `đ`, `ł`, `ħ`
-- and `œ` are letters of their own, and `ı` is the dotless `i`, so the
-- index keeps a folded copy of the three text columns. `browse::fold`
-- folds the query the same way before it reaches FTS5.
--
-- The pairs, from the inner `replace` out: æ→ae, Æ→ae, œ→oe, Œ→oe,
-- ø→o, Ø→o, ß→ss, ẞ→ss, þ→th, Þ→th, ð→d, Ð→d, đ→d, Đ→d, ł→l,
-- Ł→l, ħ→h, Ħ→h, ı→i.
--
-- The folded columns are virtual: adding them rewrites and keeps no row,
-- and only the derived index below is rebuilt. The rows of `media_items`
-- (titles, edits and watch state) are not changed.

ALTER TABLE media_items ADD COLUMN search_title TEXT
    GENERATED ALWAYS AS (
        replace(replace(replace(replace(replace(replace(
        replace(replace(replace(replace(replace(replace(
        replace(replace(replace(replace(replace(replace(
        replace(title, 'æ', 'ae'),
        'Æ', 'ae'), 'œ', 'oe'), 'Œ', 'oe'), 'ø', 'o'), 'Ø', 'o'),
        'ß', 'ss'), 'ẞ', 'ss'), 'þ', 'th'), 'Þ', 'th'), 'ð', 'd'),
        'Ð', 'd'), 'đ', 'd'), 'Đ', 'd'), 'ł', 'l'), 'Ł', 'l'), 'ħ', 'h'),
        'Ħ', 'h'), 'ı', 'i')
    ) VIRTUAL;

ALTER TABLE media_items ADD COLUMN search_original_title TEXT
    GENERATED ALWAYS AS (
        replace(replace(replace(replace(replace(replace(
        replace(replace(replace(replace(replace(replace(
        replace(replace(replace(replace(replace(replace(
        replace(original_title, 'æ', 'ae'),
        'Æ', 'ae'), 'œ', 'oe'), 'Œ', 'oe'), 'ø', 'o'), 'Ø', 'o'),
        'ß', 'ss'), 'ẞ', 'ss'), 'þ', 'th'), 'Þ', 'th'), 'ð', 'd'),
        'Ð', 'd'), 'đ', 'd'), 'Đ', 'd'), 'ł', 'l'), 'Ł', 'l'), 'ħ', 'h'),
        'Ħ', 'h'), 'ı', 'i')
    ) VIRTUAL;

ALTER TABLE media_items ADD COLUMN search_overview TEXT
    GENERATED ALWAYS AS (
        replace(replace(replace(replace(replace(replace(
        replace(replace(replace(replace(replace(replace(
        replace(replace(replace(replace(replace(replace(
        replace(overview, 'æ', 'ae'),
        'Æ', 'ae'), 'œ', 'oe'), 'Œ', 'oe'), 'ø', 'o'), 'Ø', 'o'),
        'ß', 'ss'), 'ẞ', 'ss'), 'þ', 'th'), 'Þ', 'th'), 'ð', 'd'),
        'Ð', 'd'), 'đ', 'd'), 'Đ', 'd'), 'ł', 'l'), 'Ł', 'l'), 'ħ', 'h'),
        'Ħ', 'h'), 'ı', 'i')
    ) VIRTUAL;

DROP TRIGGER media_items_fts_insert;
DROP TRIGGER media_items_fts_delete;
DROP TRIGGER media_items_fts_update;
DROP TABLE media_items_fts;

CREATE VIRTUAL TABLE media_items_fts USING fts5(
    search_title, search_original_title, search_overview,
    content='media_items', content_rowid='id',
    tokenize = 'unicode61 remove_diacritics 2'
);
CREATE TRIGGER media_items_fts_insert AFTER INSERT ON media_items BEGIN
    INSERT INTO media_items_fts(rowid, search_title, search_original_title, search_overview)
    VALUES (new.id, new.search_title, new.search_original_title, new.search_overview);
END;
CREATE TRIGGER media_items_fts_delete AFTER DELETE ON media_items BEGIN
    INSERT INTO media_items_fts(media_items_fts, rowid, search_title, search_original_title, search_overview)
    VALUES ('delete', old.id, old.search_title, old.search_original_title, old.search_overview);
END;
CREATE TRIGGER media_items_fts_update AFTER UPDATE OF title, original_title, overview ON media_items BEGIN
    INSERT INTO media_items_fts(media_items_fts, rowid, search_title, search_original_title, search_overview)
    VALUES ('delete', old.id, old.search_title, old.search_original_title, old.search_overview);
    INSERT INTO media_items_fts(rowid, search_title, search_original_title, search_overview)
    VALUES (new.id, new.search_title, new.search_original_title, new.search_overview);
END;

-- Index the items that are already there; the content is read from the
-- generated columns, so the rebuild uses the folded text too.
INSERT INTO media_items_fts(media_items_fts) VALUES('rebuild');
