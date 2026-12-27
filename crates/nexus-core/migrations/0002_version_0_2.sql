-- SHA-256 of the certificate, for connections between NEXUS programs.
ALTER TABLE proxies ADD COLUMN tls_fingerprint TEXT;
-- Two-step sign-in. The secret itself is in the encrypted secrets table.
ALTER TABLE users ADD COLUMN mfa_enabled INTEGER NOT NULL DEFAULT 0;
-- Each code works once: the time step of the last accepted code.
ALTER TABLE users ADD COLUMN mfa_last_step INTEGER NOT NULL DEFAULT 0;
CREATE TABLE recovery_codes (
    code_hash TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE
);
CREATE INDEX recovery_codes_user ON recovery_codes (user_id);
-- The profile or proxy that a command to a node is about.
ALTER TABLE node_commands ADD COLUMN target TEXT;
ALTER TABLE browser_profiles ADD COLUMN tags TEXT NOT NULL DEFAULT '[]';
-- People who only see the environments that were shared with them.
ALTER TABLE users ADD COLUMN restricted INTEGER NOT NULL DEFAULT 0;
CREATE TABLE environment_access (
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    environment_id TEXT NOT NULL REFERENCES environments (id) ON DELETE CASCADE,
    PRIMARY KEY (user_id, environment_id)
);
CREATE INDEX environment_access_environment ON environment_access (environment_id);
