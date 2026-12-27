-- Settings for testing websites on other screens. Never real hardware.
CREATE TABLE device_profiles (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE,
    config TEXT NOT NULL,
    created_at TEXT NOT NULL
);
ALTER TABLE browser_profiles ADD COLUMN device_id TEXT REFERENCES device_profiles (id) ON DELETE SET NULL;
CREATE TABLE browser_inspections (
    id TEXT PRIMARY KEY,
    profile_id TEXT REFERENCES browser_profiles (id) ON DELETE SET NULL,
    title TEXT NOT NULL,
    score INTEGER,
    report TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX browser_inspections_created ON browser_inspections (created_at);
CREATE TABLE network_inspections (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('ip', 'diagnostics')),
    title TEXT NOT NULL,
    report TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX network_inspections_created ON network_inspections (created_at);
