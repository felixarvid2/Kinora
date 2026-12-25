-- Metadata for played titles. Only progress or an explicit bookmark can
-- put a title in the library. Never store playback URLs in this table.
CREATE TABLE stream_catalogue (
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    location TEXT NOT NULL,
    title TEXT NOT NULL,
    year INTEGER,
    poster TEXT,
    episodes TEXT NOT NULL,
    PRIMARY KEY (user_id, location)
);
CREATE INDEX stream_history_title ON watch_history(user_id, location, id DESC)
    WHERE title IS NOT NULL;
