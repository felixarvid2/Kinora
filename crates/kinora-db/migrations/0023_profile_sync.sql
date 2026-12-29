-- Explicit watched/unwatched changes start new generations of playback.
-- Record an unwatched choice even when the last position has been cleared.
ALTER TABLE catalogue_base ADD COLUMN mark INTEGER NOT NULL DEFAULT 0;
CREATE TABLE catalogue_marks (
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    location TEXT NOT NULL,
    mark INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, location)
);

CREATE VIEW catalogue_events AS
    SELECT user_id, location, position_ms, duration_ms, updated_at, 0 AS completed, 1 AS actual
        FROM playback_positions WHERE position_ms > 0
    UNION ALL
    SELECT user_id, location, 0, duration_ms, COALESCE(ended_at, started_at), 1, 1
        FROM watch_history WHERE completed = 1
    UNION ALL
    SELECT user_id, location, 0, NULL, updated_at, (mark & 1), 0
        FROM catalogue_marks;

-- Per-slot revisions allow an offline subtitle edit and a queue move to
-- merge independently. A removed queue entry retains its revision.
CREATE TABLE profile_entries (
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    slot TEXT NOT NULL,
    revision INTEGER NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (user_id, slot)
);
