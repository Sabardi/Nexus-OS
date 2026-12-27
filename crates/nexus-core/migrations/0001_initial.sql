-- NEXUS OS initial schema. Timestamps are RFC 3339 UTC text, ids are UUID v4 text.
CREATE TABLE users (
    id TEXT PRIMARY KEY,
    username TEXT NOT NULL UNIQUE COLLATE NOCASE,
    password_hash TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('owner', 'administrator', 'operator', 'viewer')),
    disabled INTEGER NOT NULL DEFAULT 0,
    failed_logins INTEGER NOT NULL DEFAULT 0,
    locked_until TEXT,
    created_at TEXT NOT NULL,
    last_login_at TEXT
);

CREATE TABLE sessions (
    token_hash TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL
);
CREATE INDEX sessions_user ON sessions (user_id);

-- Encrypted at rest. Plaintext never reaches this table.
CREATE TABLE secrets (
    id TEXT PRIMARY KEY,
    nonce BLOB NOT NULL,
    ciphertext BLOB NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE proxies (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE,
    kind TEXT NOT NULL CHECK (kind IN ('local', 'remote')),
    engine TEXT NOT NULL DEFAULT 'builtin',
    protocol TEXT NOT NULL CHECK (protocol IN ('http', 'socks5')),
    host TEXT NOT NULL,
    port INTEGER NOT NULL CHECK (port BETWEEN 1 AND 65535),
    username TEXT,
    secret_id TEXT REFERENCES secrets (id) ON DELETE SET NULL,
    egress_ip TEXT,
    max_connections INTEGER NOT NULL DEFAULT 256,
    connect_timeout_s INTEGER NOT NULL DEFAULT 15,
    idle_timeout_s INTEGER NOT NULL DEFAULT 300,
    allow_private_destinations INTEGER NOT NULL DEFAULT 0,
    autostart INTEGER NOT NULL DEFAULT 0,
    provider TEXT NOT NULL DEFAULT '',
    last_check TEXT,
    created_at TEXT NOT NULL
);
CREATE UNIQUE INDEX proxies_local_port ON proxies (port) WHERE kind = 'local';

CREATE TABLE environments (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE,
    description TEXT NOT NULL DEFAULT '',
    policy TEXT NOT NULL CHECK (policy IN ('proxy_required', 'fail_closed', 'manual_direct', 'approved_failover')),
    proxy_id TEXT REFERENCES proxies (id) ON DELETE RESTRICT,
    failover_proxy_id TEXT REFERENCES proxies (id) ON DELETE RESTRICT,
    created_at TEXT NOT NULL,
    last_used_at TEXT
);

CREATE TABLE browser_profiles (
    id TEXT PRIMARY KEY,
    environment_id TEXT NOT NULL REFERENCES environments (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    proxy_id TEXT REFERENCES proxies (id) ON DELETE RESTRICT,
    settings TEXT NOT NULL,
    notes TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL,
    last_used_at TEXT,
    UNIQUE (environment_id, name)
);

CREATE TABLE ip_inventory (
    id TEXT PRIMARY KEY,
    address TEXT NOT NULL UNIQUE,
    provider TEXT NOT NULL,
    server TEXT NOT NULL DEFAULT '',
    interface TEXT NOT NULL DEFAULT '',
    allocation_status TEXT NOT NULL CHECK (allocation_status IN ('active', 'pending', 'released')),
    notes TEXT NOT NULL DEFAULT '',
    egress_ip TEXT,
    health TEXT NOT NULL DEFAULT 'unchecked' CHECK (health IN ('unchecked', 'verified', 'mismatch', 'failed')),
    health_detail TEXT NOT NULL DEFAULT '',
    last_checked_at TEXT,
    created_at TEXT NOT NULL
);

CREATE TABLE nodes (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    os TEXT NOT NULL,
    agent_version TEXT NOT NULL,
    public_key TEXT NOT NULL UNIQUE,
    capabilities TEXT NOT NULL DEFAULT '[]',
    metrics TEXT,
    created_at TEXT NOT NULL,
    last_heartbeat_at TEXT
);

CREATE TABLE enrollment_tokens (
    token_hash TEXT PRIMARY KEY,
    created_by TEXT NOT NULL,
    expires_at TEXT NOT NULL
);

CREATE TABLE node_commands (
    id TEXT PRIMARY KEY,
    node_id TEXT NOT NULL REFERENCES nodes (id) ON DELETE CASCADE,
    action TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('queued', 'sent', 'succeeded', 'failed', 'expired')),
    result TEXT,
    created_by TEXT NOT NULL,
    created_at TEXT NOT NULL,
    finished_at TEXT
);
CREATE INDEX node_commands_node ON node_commands (node_id, status);

CREATE TABLE automation_tasks (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE,
    profile_id TEXT NOT NULL REFERENCES browser_profiles (id) ON DELETE CASCADE,
    steps TEXT NOT NULL,
    headless INTEGER NOT NULL DEFAULT 0,
    timeout_s INTEGER NOT NULL DEFAULT 120,
    retry_limit INTEGER NOT NULL DEFAULT 0,
    interval_minutes INTEGER,
    enabled INTEGER NOT NULL DEFAULT 1,
    next_run_at TEXT,
    created_at TEXT NOT NULL
);

CREATE TABLE automation_runs (
    id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL REFERENCES automation_tasks (id) ON DELETE CASCADE,
    trigger TEXT NOT NULL CHECK (trigger IN ('manual', 'schedule')),
    status TEXT NOT NULL CHECK (status IN ('queued', 'running', 'succeeded', 'failed', 'timed_out', 'cancelled')),
    attempt INTEGER NOT NULL DEFAULT 0,
    log TEXT NOT NULL DEFAULT '[]',
    result TEXT NOT NULL DEFAULT '{}',
    error TEXT,
    created_at TEXT NOT NULL,
    finished_at TEXT
);
CREATE INDEX automation_runs_task ON automation_runs (task_id, created_at);

CREATE TABLE system_settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- Append-only. Each row carries the hash of the previous one, so edits are detectable.
CREATE TABLE audit_logs (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    at TEXT NOT NULL,
    actor TEXT NOT NULL,
    action TEXT NOT NULL,
    target TEXT NOT NULL,
    outcome TEXT NOT NULL CHECK (outcome IN ('success', 'denied', 'failure')),
    detail TEXT NOT NULL DEFAULT '',
    prev_hash TEXT NOT NULL,
    hash TEXT NOT NULL
);
CREATE TRIGGER audit_logs_no_update BEFORE UPDATE ON audit_logs
BEGIN SELECT RAISE(ABORT, 'audit log is append-only'); END;
CREATE TRIGGER audit_logs_no_delete BEFORE DELETE ON audit_logs
BEGIN SELECT RAISE(ABORT, 'audit log is append-only'); END;

CREATE TABLE notifications (
    id TEXT PRIMARY KEY,
    severity TEXT NOT NULL CHECK (severity IN ('info', 'warning', 'critical')),
    source TEXT NOT NULL,
    message TEXT NOT NULL,
    created_at TEXT NOT NULL,
    read_at TEXT
);
