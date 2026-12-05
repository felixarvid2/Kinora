-- Kinora initial schema. See DATABASE_SCHEMA.md for the rationale.
-- Timestamps are Unix epoch seconds (INTEGER, UTC). Durations are milliseconds.


-- Users. A single local user (id 1) exists from the start so that per-user
-- data (watch state, favorites, playlists) does not need a migration when the
-- media server adds accounts.
CREATE TABLE users (
    id            INTEGER PRIMARY KEY,
    name          TEXT NOT NULL UNIQUE,
    password_hash TEXT,                 -- NULL: local user, no password
    is_admin      INTEGER NOT NULL DEFAULT 0,
    created_at    INTEGER NOT NULL
);
INSERT INTO users (id, name, is_admin, created_at) VALUES (1, 'local', 1, CAST(strftime('%s','now') AS INTEGER));

-- Key/value settings. Each value is a JSON document (one per settings section
-- or per plugin key).
CREATE TABLE settings (
    key        TEXT PRIMARY KEY,
    value      TEXT NOT NULL CHECK (json_valid(value)),
    updated_at INTEGER NOT NULL
);

-- Libraries and the folders they index.
CREATE TABLE libraries (
    id         INTEGER PRIMARY KEY,
    name       TEXT NOT NULL,
    kind       TEXT NOT NULL CHECK (kind IN ('movies','tv','anime','music','home_videos','other')),
    position   INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE library_folders (
    id              INTEGER PRIMARY KEY,
    library_id      INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    path            TEXT NOT NULL,       -- absolute local path or URI (smb://...)
    last_scanned_at INTEGER,
    UNIQUE (library_id, path)
);

-- One row per file on disk. Technical facts only; what the file *is* lives in
-- media_items.
CREATE TABLE media_files (
    id            INTEGER PRIMARY KEY,
    library_id    INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    folder_id     INTEGER REFERENCES library_folders(id) ON DELETE CASCADE,
    path          TEXT NOT NULL UNIQUE,
    size_bytes    INTEGER NOT NULL,
    modified_at   INTEGER NOT NULL,      -- file mtime, used for incremental scans
    kind          TEXT NOT NULL CHECK (kind IN ('video','audio')),
    container     TEXT,
    duration_ms   INTEGER,
    bitrate       INTEGER,
    width         INTEGER,               -- of the default video stream, denormalised for filtering
    height        INTEGER,
    probe_json    TEXT CHECK (probe_json IS NULL OR json_valid(probe_json)),
    probed_at     INTEGER,
    missing_since INTEGER,               -- set when a scan no longer finds the file
    added_at      INTEGER NOT NULL
);
CREATE INDEX media_files_library ON media_files(library_id);
CREATE INDEX media_files_folder ON media_files(folder_id);

CREATE TABLE media_streams (
    id          INTEGER PRIMARY KEY,
    file_id     INTEGER NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
    stream_index INTEGER NOT NULL,
    kind        TEXT NOT NULL CHECK (kind IN ('video','audio','subtitle','attachment','data')),
    codec       TEXT,
    profile     TEXT,
    language    TEXT,
    title       TEXT,
    width       INTEGER,
    height      INTEGER,
    frame_rate  REAL,
    hdr         TEXT,
    channels    INTEGER,
    channel_layout TEXT,
    sample_rate INTEGER,
    bit_depth   INTEGER,
    is_default  INTEGER NOT NULL DEFAULT 0,
    is_forced   INTEGER NOT NULL DEFAULT 0,
    UNIQUE (file_id, stream_index)
);

-- External subtitle files found next to a media file.
CREATE TABLE external_subtitles (
    id       INTEGER PRIMARY KEY,
    file_id  INTEGER NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
    path     TEXT NOT NULL UNIQUE,
    format   TEXT NOT NULL,
    language TEXT,
    is_forced INTEGER NOT NULL DEFAULT 0
);

-- Logical media: movies, shows, seasons, episodes, artists, albums, tracks
-- and loose videos. Hierarchies use parent_id (episode -> season -> show,
-- track -> album -> artist).
CREATE TABLE media_items (
    id             INTEGER PRIMARY KEY,
    library_id     INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    kind           TEXT NOT NULL CHECK (kind IN ('movie','show','season','episode','artist','album','track','video')),
    parent_id      INTEGER REFERENCES media_items(id) ON DELETE CASCADE,
    title          TEXT NOT NULL,
    sort_title     TEXT NOT NULL,
    original_title TEXT,
    year           INTEGER,
    release_date   TEXT,                 -- ISO 8601 date
    overview       TEXT,
    tagline        TEXT,
    runtime_ms     INTEGER,
    rating         REAL,                 -- community rating 0-10
    content_rating TEXT,                 -- e.g. PG-13
    season_number  INTEGER,
    episode_number INTEGER,
    episode_number_end INTEGER,          -- multi-episode files
    track_number   INTEGER,
    disc_number    INTEGER,
    match_status   TEXT NOT NULL DEFAULT 'unmatched' CHECK (match_status IN ('unmatched','matched','manual','failed')),
    -- JSON array of field names the user edited; providers never overwrite them.
    locked_fields  TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(locked_fields)),
    metadata_updated_at INTEGER,
    added_at       INTEGER NOT NULL,
    updated_at     INTEGER NOT NULL
);
CREATE INDEX media_items_library_kind ON media_items(library_id, kind);
CREATE INDEX media_items_parent ON media_items(parent_id);
CREATE INDEX media_items_added ON media_items(added_at);
CREATE INDEX media_items_sort ON media_items(kind, sort_title);

-- Which files play an item. Many-to-many: a movie can have several versions,
-- one file can hold several episodes.
CREATE TABLE media_item_files (
    item_id INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    file_id INTEGER NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
    PRIMARY KEY (item_id, file_id)
);
CREATE INDEX media_item_files_file ON media_item_files(file_id);

CREATE TABLE external_ids (
    item_id     INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    provider    TEXT NOT NULL,           -- tmdb, tvmaze, imdb, tvdb, musicbrainz, ...
    external_id TEXT NOT NULL,
    PRIMARY KEY (item_id, provider)
);
CREATE INDEX external_ids_lookup ON external_ids(provider, external_id);

CREATE TABLE genres (
    id   INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE
);
CREATE TABLE item_genres (
    item_id  INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    genre_id INTEGER NOT NULL REFERENCES genres(id) ON DELETE CASCADE,
    PRIMARY KEY (item_id, genre_id)
);

CREATE TABLE people (
    id         INTEGER PRIMARY KEY,
    name       TEXT NOT NULL,
    provider   TEXT,
    external_id TEXT,
    photo_path TEXT,
    UNIQUE (provider, external_id)
);
CREATE TABLE credits (
    item_id   INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    person_id INTEGER NOT NULL REFERENCES people(id) ON DELETE CASCADE,
    role      TEXT NOT NULL CHECK (role IN ('actor','director','writer','producer','composer','creator','artist')),
    character TEXT,
    position  INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (item_id, person_id, role)
);

-- Artwork. local_path is relative to the artwork cache directory.
CREATE TABLE artwork (
    id          INTEGER PRIMARY KEY,
    item_id     INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    kind        TEXT NOT NULL CHECK (kind IN ('poster','backdrop','thumb','logo','banner','cover')),
    source      TEXT NOT NULL,           -- provider name, 'local' or 'generated'
    remote_url  TEXT,
    local_path  TEXT,
    width       INTEGER,
    height      INTEGER,
    is_selected INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX artwork_item ON artwork(item_id, kind);
CREATE UNIQUE INDEX artwork_selected ON artwork(item_id, kind) WHERE is_selected = 1;

-- Per-user state for library items.
CREATE TABLE user_item_data (
    user_id         INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    item_id         INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    watched         INTEGER NOT NULL DEFAULT 0,
    play_count      INTEGER NOT NULL DEFAULT 0,
    last_played_at  INTEGER,
    favorite        INTEGER NOT NULL DEFAULT 0,
    watch_later     INTEGER NOT NULL DEFAULT 0,
    user_rating     REAL,
    PRIMARY KEY (user_id, item_id)
);

-- Resume positions keyed by location (a canonical path or URL), so files that
-- were opened directly without being indexed can resume too.
CREATE TABLE playback_positions (
    user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    location    TEXT NOT NULL,
    file_id     INTEGER REFERENCES media_files(id) ON DELETE SET NULL,
    position_ms INTEGER NOT NULL,
    duration_ms INTEGER,
    -- Selected tracks and delays, restored on resume.
    audio_track    INTEGER,
    subtitle_track INTEGER,
    subtitle_delay_ms INTEGER NOT NULL DEFAULT 0,
    audio_delay_ms    INTEGER NOT NULL DEFAULT 0,
    updated_at  INTEGER NOT NULL,
    PRIMARY KEY (user_id, location)
);

CREATE TABLE watch_history (
    id          INTEGER PRIMARY KEY,
    user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    location    TEXT NOT NULL,
    title       TEXT,
    file_id     INTEGER REFERENCES media_files(id) ON DELETE SET NULL,
    item_id     INTEGER REFERENCES media_items(id) ON DELETE SET NULL,
    started_at  INTEGER NOT NULL,
    ended_at    INTEGER,
    position_ms INTEGER,
    duration_ms INTEGER,
    completed   INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX watch_history_user_time ON watch_history(user_id, started_at DESC);

-- Collections: manual lists or saved smart filters (filter_json).
CREATE TABLE collections (
    id          INTEGER PRIMARY KEY,
    name        TEXT NOT NULL,
    description TEXT,
    kind        TEXT NOT NULL CHECK (kind IN ('manual','smart','provider')),
    filter_json TEXT CHECK (filter_json IS NULL OR json_valid(filter_json)),
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);
CREATE TABLE collection_items (
    collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    item_id       INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    position      INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (collection_id, item_id)
);

CREATE TABLE playlists (
    id         INTEGER PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name       TEXT NOT NULL,
    kind       TEXT NOT NULL CHECK (kind IN ('standard','smart')),
    rules_json TEXT CHECK (rules_json IS NULL OR json_valid(rules_json)),
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE TABLE playlist_entries (
    id          INTEGER PRIMARY KEY,
    playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL,
    item_id     INTEGER REFERENCES media_items(id) ON DELETE CASCADE,
    location    TEXT,                    -- for entries that are not in the library
    title       TEXT,
    CHECK (item_id IS NOT NULL OR location IS NOT NULL)
);
CREATE INDEX playlist_entries_order ON playlist_entries(playlist_id, position);

-- Cached provider responses, so repeated scans do not hit the network.
CREATE TABLE metadata_cache (
    provider    TEXT NOT NULL,
    request_key TEXT NOT NULL,
    response    TEXT NOT NULL,
    fetched_at  INTEGER NOT NULL,
    expires_at  INTEGER NOT NULL,
    PRIMARY KEY (provider, request_key)
);

-- Network locations the user saved (SMB shares, HTTP sources, ...).
-- Secrets are kept in the OS keychain; credential_ref names the entry.
CREATE TABLE network_sources (
    id             INTEGER PRIMARY KEY,
    name           TEXT NOT NULL,
    kind           TEXT NOT NULL CHECK (kind IN ('smb','nfs','http','ftp','webdav','dlna')),
    uri            TEXT NOT NULL,
    username       TEXT,
    credential_ref TEXT,
    created_at     INTEGER NOT NULL
);

CREATE TABLE plugins (
    id           TEXT PRIMARY KEY,       -- reverse-DNS id from the manifest
    version      TEXT NOT NULL,
    enabled      INTEGER NOT NULL DEFAULT 1,
    manifest     TEXT NOT NULL CHECK (json_valid(manifest)),
    -- JSON array of permissions the user granted.
    granted_permissions TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(granted_permissions)),
    installed_at INTEGER NOT NULL
);

-- Full-text search over titles and descriptions.
CREATE VIRTUAL TABLE media_items_fts USING fts5(
    title, original_title, overview,
    content='media_items', content_rowid='id',
    tokenize = 'unicode61 remove_diacritics 2'
);
CREATE TRIGGER media_items_fts_insert AFTER INSERT ON media_items BEGIN
    INSERT INTO media_items_fts(rowid, title, original_title, overview)
    VALUES (new.id, new.title, new.original_title, new.overview);
END;
CREATE TRIGGER media_items_fts_delete AFTER DELETE ON media_items BEGIN
    INSERT INTO media_items_fts(media_items_fts, rowid, title, original_title, overview)
    VALUES ('delete', old.id, old.title, old.original_title, old.overview);
END;
CREATE TRIGGER media_items_fts_update AFTER UPDATE OF title, original_title, overview ON media_items BEGIN
    INSERT INTO media_items_fts(media_items_fts, rowid, title, original_title, overview)
    VALUES ('delete', old.id, old.title, old.original_title, old.overview);
    INSERT INTO media_items_fts(rowid, title, original_title, overview)
    VALUES (new.id, new.title, new.original_title, new.overview);
END;
