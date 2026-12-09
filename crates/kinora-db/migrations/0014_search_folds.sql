-- Search finds a title without its accented letters, also for the letters
-- that are letters of their own and that the FTS5 tokenizer
-- (`unicode61 remove_diacritics 2`) cannot fold: `æ`, `œ`, `ø`, `ß`, `þ`,
-- `ð`, `đ`, `ł`, `ħ` and the Turkish dotless `ı` (TD-27). The index is over
-- folded copies of the three columns, in both cases, so `soren` and `Søren`
-- reach the same text.
--
-- The copies are virtual generated columns, so this adds no column data and
-- rewrites no item row: only the derived index is dropped, recreated and
-- rebuilt from the generated text.

ALTER TABLE media_items ADD COLUMN search_title TEXT GENERATED ALWAYS AS (
    replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(
    replace(replace(replace(replace(replace(replace(replace(replace(replace(
        title,
        'æ', 'ae'),
        'œ', 'oe'),
        'ø', 'o'),
        'ß', 'ss'),
        'þ', 'th'),
        'ð', 'd'),
        'đ', 'd'),
        'ł', 'l'),
        'ħ', 'h'),
        'ı', 'i'),
        'Æ', 'Ae'),
        'Œ', 'Oe'),
        'Ø', 'O'),
        'ẞ', 'SS'),
        'Þ', 'Th'),
        'Ð', 'D'),
        'Đ', 'D'),
        'Ł', 'L'),
        'Ħ', 'H')
) VIRTUAL;
ALTER TABLE media_items ADD COLUMN search_original_title TEXT GENERATED ALWAYS AS (
    replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(
    replace(replace(replace(replace(replace(replace(replace(replace(replace(
        original_title,
        'æ', 'ae'),
        'œ', 'oe'),
        'ø', 'o'),
        'ß', 'ss'),
        'þ', 'th'),
        'ð', 'd'),
        'đ', 'd'),
        'ł', 'l'),
        'ħ', 'h'),
        'ı', 'i'),
        'Æ', 'Ae'),
        'Œ', 'Oe'),
        'Ø', 'O'),
        'ẞ', 'SS'),
        'Þ', 'Th'),
        'Ð', 'D'),
        'Đ', 'D'),
        'Ł', 'L'),
        'Ħ', 'H')
) VIRTUAL;
ALTER TABLE media_items ADD COLUMN search_overview TEXT GENERATED ALWAYS AS (
    replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(
    replace(replace(replace(replace(replace(replace(replace(replace(replace(
        overview,
        'æ', 'ae'),
        'œ', 'oe'),
        'ø', 'o'),
        'ß', 'ss'),
        'þ', 'th'),
        'ð', 'd'),
        'đ', 'd'),
        'ł', 'l'),
        'ħ', 'h'),
        'ı', 'i'),
        'Æ', 'Ae'),
        'Œ', 'Oe'),
        'Ø', 'O'),
        'ẞ', 'SS'),
        'Þ', 'Th'),
        'Ð', 'D'),
        'Đ', 'D'),
        'Ł', 'L'),
        'Ħ', 'H')
) VIRTUAL;

-- The triggers insert and delete the folded text, so every write path (scan,
-- match, manual edit, organisation) keeps the index in step with the columns.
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
INSERT INTO media_items_fts(media_items_fts) VALUES('rebuild');
