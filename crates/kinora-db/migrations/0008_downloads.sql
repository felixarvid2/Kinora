-- Offline copies of items on Kinora servers. `path` is relative to the
-- data folder; a download in progress is written to `path` + ".part".
CREATE TABLE downloads (
    id             INTEGER PRIMARY KEY,
    server_id      INTEGER NOT NULL REFERENCES remote_servers(id) ON DELETE CASCADE,
    item_id        INTEGER NOT NULL,
    title          TEXT NOT NULL,
    subtitle       TEXT,
    kind           TEXT NOT NULL,
    poster         TEXT,
    path           TEXT NOT NULL UNIQUE,
    size_bytes     INTEGER,
    received_bytes INTEGER NOT NULL DEFAULT 0,
    -- queued, downloading, paused, done, failed
    status         TEXT NOT NULL,
    error          TEXT,
    created_at     INTEGER NOT NULL,
    completed_at   INTEGER,
    UNIQUE (server_id, item_id)
);
