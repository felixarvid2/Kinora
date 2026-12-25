-- A library bookmark survives the end of playback and folder rescans.
-- The catalogue location includes the episode, independently of the encode.
CREATE TABLE saved_streams (
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    location TEXT NOT NULL,
    title TEXT NOT NULL,
    year INTEGER,
    poster TEXT,
    kind TEXT NOT NULL CHECK (kind IN ('direct', 'torrent')),
    quality TEXT NOT NULL,
    filename TEXT NOT NULL,
    source TEXT,
    saved_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, location)
);
