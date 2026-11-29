CREATE TABLE IF NOT EXISTS policy_agents (
    name TEXT PRIMARY KEY,
    description TEXT NOT NULL,
    model TEXT,
    tools TEXT,
    max_turns INTEGER,
    body TEXT NOT NULL,
    source_path TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    status TEXT NOT NULL DEFAULT 'approved',
    scope TEXT NOT NULL DEFAULT 'project',
    properties TEXT NOT NULL DEFAULT '{}',
    export_path TEXT,
    export_hash TEXT
);
