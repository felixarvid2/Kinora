-- Kinora media servers this app signs in to. The sign-in token is in the OS
-- keychain; credential_ref only names the entry.
CREATE TABLE remote_servers (
    id             INTEGER PRIMARY KEY,
    name           TEXT NOT NULL,
    url            TEXT NOT NULL UNIQUE,
    username       TEXT NOT NULL,
    credential_ref TEXT NOT NULL,
    created_at     INTEGER NOT NULL
);
