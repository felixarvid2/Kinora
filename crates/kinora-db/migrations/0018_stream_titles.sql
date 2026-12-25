-- A link to the catalogue detail page, independent of sources and downloads.
CREATE TABLE saved_stream_titles (
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    location TEXT NOT NULL,
    title TEXT NOT NULL,
    year INTEGER,
    poster TEXT,
    saved_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, location)
);
CREATE INDEX watched_by_location ON watch_history(user_id, location) WHERE completed = 1;
