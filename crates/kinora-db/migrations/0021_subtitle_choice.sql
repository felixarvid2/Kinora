-- mpv track numbers can change between encodes of one episode.
ALTER TABLE playback_positions ADD COLUMN subtitle_choice TEXT;

-- User-selected files can be outside the shared plugin download directory.
CREATE TABLE stream_subtitles (
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    location TEXT NOT NULL,
    path TEXT NOT NULL,
    added_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, location, path)
);
