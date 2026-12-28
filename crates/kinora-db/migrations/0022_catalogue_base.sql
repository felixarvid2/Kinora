-- Last mutually acknowledged state. Profile databases and server logins
-- must never share these even when they use identical catalogue ids.
CREATE TABLE catalogue_base (
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    server_id INTEGER NOT NULL REFERENCES remote_servers(id) ON DELETE CASCADE,
    account TEXT NOT NULL,
    location TEXT NOT NULL,
    position_ms INTEGER NOT NULL,
    duration_ms INTEGER,
    updated_at INTEGER NOT NULL,
    completed INTEGER NOT NULL,
    PRIMARY KEY (user_id, server_id, account, location)
);
