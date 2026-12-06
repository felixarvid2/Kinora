-- Subtitles a subtitle plugin downloaded for what was playing, by the same
-- location key as playback positions; loaded again whenever it plays.
CREATE TABLE downloaded_subtitles (
    location TEXT NOT NULL,
    path     TEXT NOT NULL,
    added_at INTEGER NOT NULL,
    PRIMARY KEY (location, path)
);
