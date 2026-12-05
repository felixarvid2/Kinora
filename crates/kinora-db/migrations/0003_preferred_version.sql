-- The version (file) the user chose to play for an item with several files.
-- NULL means "the best one": present, highest resolution, largest.
ALTER TABLE user_item_data ADD COLUMN preferred_file_id INTEGER REFERENCES media_files(id) ON DELETE SET NULL;
