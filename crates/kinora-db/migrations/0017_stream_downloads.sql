-- Keep the existing download queue, including partial server downloads.
-- A catalogue copy belongs to a user and has no remote Kinora server.
CREATE TABLE downloads_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    server_id INTEGER REFERENCES remote_servers(id) ON DELETE CASCADE,
    item_id INTEGER NOT NULL,
    title TEXT NOT NULL,
    subtitle TEXT,
    kind TEXT NOT NULL,
    poster TEXT,
    path TEXT NOT NULL UNIQUE,
    size_bytes INTEGER,
    received_bytes INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL,
    error TEXT,
    created_at INTEGER NOT NULL,
    completed_at INTEGER,
    max_height INTEGER,
    progress REAL,
    user_id INTEGER REFERENCES users(id) ON DELETE CASCADE,
    stream_location TEXT,
    stream_source TEXT,
    stream_filename TEXT,
    stream_kind TEXT,
    CHECK ((server_id IS NULL) = (stream_location IS NOT NULL)),
    UNIQUE (server_id, item_id),
    UNIQUE (user_id, stream_location)
);
INSERT INTO downloads_new (id, server_id, item_id, title, subtitle, kind, poster, path, size_bytes,
    received_bytes, status, error, created_at, completed_at, max_height, progress)
SELECT id, server_id, item_id, title, subtitle, kind, poster, path, size_bytes,
    received_bytes, status, error, created_at, completed_at, max_height, progress FROM downloads;
DROP TABLE downloads;
ALTER TABLE downloads_new RENAME TO downloads;
