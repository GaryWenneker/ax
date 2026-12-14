-- ============================================
-- GLOBAL MULTI-TENANT DATABASE SCHEMA
-- Location: ~/.ax/global.db (override: AX_GLOBAL_DB)
-- ============================================

PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS workspaces (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    path TEXT NOT NULL UNIQUE,
    created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    last_sync TIMESTAMP
);

CREATE TABLE IF NOT EXISTS projects (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    path TEXT NOT NULL UNIQUE,
    workspace_id INTEGER,
    created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    last_sync TIMESTAMP,
    node_count INTEGER DEFAULT 0,
    doc_count INTEGER DEFAULT 0,
    FOREIGN KEY (workspace_id) REFERENCES workspaces(id)
);

CREATE TABLE IF NOT EXISTS sync_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source_project TEXT NOT NULL,
    target_type TEXT NOT NULL CHECK(target_type IN ('global', 'project')),
    record_count INTEGER NOT NULL,
    node_types TEXT,
    duration_ms INTEGER,
    errors TEXT,
    synced_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS global_nodes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id INTEGER NOT NULL,
    source_id TEXT NOT NULL,
    node_type TEXT NOT NULL,
    name TEXT NOT NULL,
    file_path TEXT,
    content_hash TEXT NOT NULL,
    source_db_version INTEGER,
    synced_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    UNIQUE(project_id, source_id),
    FOREIGN KEY (project_id) REFERENCES projects(id)
);

CREATE TABLE IF NOT EXISTS global_documents (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id INTEGER NOT NULL,
    file_path TEXT NOT NULL,
    doc_type TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    word_count INTEGER DEFAULT 0,
    link_count INTEGER DEFAULT 0,
    synced_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    UNIQUE(project_id, file_path),
    FOREIGN KEY (project_id) REFERENCES projects(id)
);

CREATE TABLE IF NOT EXISTS global_edges (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id INTEGER NOT NULL,
    source_node TEXT NOT NULL,
    target_node TEXT NOT NULL,
    edge_type TEXT NOT NULL,
    content_hash_source TEXT,
    content_hash_target TEXT,
    synced_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (project_id) REFERENCES projects(id)
);

CREATE TABLE IF NOT EXISTS cross_project_refs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source_project TEXT NOT NULL,
    target_project TEXT NOT NULL,
    source_node_name TEXT NOT NULL,
    target_node_name TEXT NOT NULL,
    ref_type TEXT NOT NULL CHECK(ref_type IN ('import', 'reference', 'duplicate')),
    created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    UNIQUE(source_project, target_project, source_node_name, target_node_name)
);

CREATE TABLE IF NOT EXISTS shared_knowledge (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    content_hash TEXT NOT NULL UNIQUE,
    node_type TEXT NOT NULL,
    name TEXT NOT NULL,
    projects TEXT NOT NULL,
    first_seen_project TEXT,
    last_synced TIMESTAMP DEFAULT CURRENT_TIMESTAMP
);

CREATE INDEX IF NOT EXISTS idx_global_nodes_project_type ON global_nodes(project_id, node_type);
CREATE INDEX IF NOT EXISTS idx_global_nodes_hash ON global_nodes(content_hash);
CREATE INDEX IF NOT EXISTS idx_global_documents_project_path ON global_documents(project_id, file_path);
-- level: 'global' rows apply on every project; 'mirror' rows are copies written by `ax global sync`.
CREATE TABLE IF NOT EXISTS global_policy_rules (
    project_id INTEGER NOT NULL,
    item_id TEXT NOT NULL,
    payload TEXT NOT NULL,
    synced_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    level TEXT NOT NULL DEFAULT 'global',
    PRIMARY KEY (project_id, item_id),
    FOREIGN KEY (project_id) REFERENCES projects(id)
);

CREATE TABLE IF NOT EXISTS global_policy_skills (
    project_id INTEGER NOT NULL,
    item_id TEXT NOT NULL,
    payload TEXT NOT NULL,
    synced_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    level TEXT NOT NULL DEFAULT 'global',
    PRIMARY KEY (project_id, item_id),
    FOREIGN KEY (project_id) REFERENCES projects(id)
);

CREATE TABLE IF NOT EXISTS global_policy_revisions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    item_id TEXT NOT NULL,
    project_id INTEGER NOT NULL,
    version INTEGER NOT NULL,
    payload TEXT NOT NULL,
    source TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_global_policy_revisions_item
    ON global_policy_revisions(kind, item_id, version DESC);


-- Team membership and authenticated clients are global installation concerns.
CREATE TABLE IF NOT EXISTS team_members (
    id TEXT PRIMARY KEY,
    display_name TEXT NOT NULL,
    email TEXT,
    role TEXT NOT NULL CHECK(role IN ('owner', 'approver', 'admin', 'member', 'readonly')),
    status TEXT NOT NULL DEFAULT 'active' CHECK(status IN ('active', 'disabled')),
    created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    last_active_at TIMESTAMP,
    -- Resized profile photo (data URL). Same installation as the member row.
    -- Project replication does not copy team_members.
    avatar_image TEXT
);

-- A member can hold multiple roles. Existing team_members.role remains a
-- strongest-role compatibility projection for older client access code.
CREATE TABLE IF NOT EXISTS member_roles (
    member_id TEXT NOT NULL REFERENCES team_members(id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK(role IN ('owner', 'approver', 'admin', 'member', 'readonly')),
    assigned_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (member_id, role)
);
CREATE INDEX IF NOT EXISTS idx_member_roles_role ON member_roles(role);

-- Members an owner appointed to change the rules and skills of the global
-- level (level = 'global' below global_policy_rules and global_policy_skills).
-- An owner needs no row. Only an owner adds or removes one.
CREATE TABLE IF NOT EXISTS global_policy_managers (
    member_id TEXT PRIMARY KEY REFERENCES team_members(id) ON DELETE CASCADE,
    granted_by TEXT,
    granted_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
);

-- Browser login is deliberately installation-global, not project scoped.
CREATE TABLE IF NOT EXISTS web_auth_settings (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    enabled INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0,1))
);
CREATE TABLE IF NOT EXISTS web_password_credentials (
    member_id TEXT PRIMARY KEY REFERENCES team_members(id) ON DELETE CASCADE,
    password_hash TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS web_passkeys (
    id TEXT PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES team_members(id) ON DELETE CASCADE,
    credential_id TEXT NOT NULL UNIQUE,
    credential_json TEXT NOT NULL,
    label TEXT NOT NULL DEFAULT 'Passkey',
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    last_used_at INTEGER,
    revoked_at INTEGER
);
CREATE INDEX IF NOT EXISTS idx_web_passkeys_member ON web_passkeys(member_id,revoked_at);
CREATE TABLE IF NOT EXISTS web_sessions (
    id TEXT NOT NULL UNIQUE,
    token_hash TEXT PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES team_members(id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    authenticated_at INTEGER NOT NULL DEFAULT (unixepoch()),
    last_seen_at INTEGER NOT NULL DEFAULT (unixepoch()),
    expires_at INTEGER NOT NULL,
    revoked_at INTEGER
);
CREATE INDEX IF NOT EXISTS idx_web_sessions_member ON web_sessions(member_id,revoked_at);
CREATE TABLE IF NOT EXISTS web_recovery_codes (
    member_id TEXT NOT NULL REFERENCES team_members(id) ON DELETE CASCADE,
    verifier TEXT NOT NULL UNIQUE,
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    consumed_at INTEGER,
    PRIMARY KEY (member_id, verifier)
);
CREATE INDEX IF NOT EXISTS idx_web_recovery_member ON web_recovery_codes(member_id,consumed_at);
CREATE TABLE IF NOT EXISTS clients (
    id TEXT PRIMARY KEY,
    member_id TEXT NOT NULL,
    display_name TEXT NOT NULL,
    client_type TEXT NOT NULL,
    scopes TEXT NOT NULL DEFAULT '[]',
    status TEXT NOT NULL DEFAULT 'active' CHECK(status IN ('active', 'revoked')),
    created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    last_seen_at TIMESTAMP,
    revoked_at TIMESTAMP,
    FOREIGN KEY (member_id) REFERENCES team_members(id)
);

CREATE INDEX IF NOT EXISTS idx_clients_member ON clients(member_id);

-- Only a verifier/hash is persisted. Plaintext tokens are returned once by the issuing layer.
CREATE TABLE IF NOT EXISTS client_credentials (
    id TEXT PRIMARY KEY,
    client_id TEXT NOT NULL,
    token_prefix TEXT NOT NULL UNIQUE,
    verifier TEXT NOT NULL,
    created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    last_used_at TIMESTAMP,
    expires_at TIMESTAMP,
    revoked_at TIMESTAMP,
    FOREIGN KEY (client_id) REFERENCES clients(id)
);

CREATE INDEX IF NOT EXISTS idx_client_credentials_client ON client_credentials(client_id);

CREATE TABLE IF NOT EXISTS replication_nodes (
    id TEXT PRIMARY KEY,
    display_name TEXT NOT NULL,
    role TEXT NOT NULL CHECK(role IN ('primary', 'replica')),
    endpoint TEXT,
    trust_state TEXT NOT NULL DEFAULT 'pending'
        CHECK(trust_state IN ('pending', 'trusted', 'revoked')),
    credential_id TEXT,
    discovered_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    approved_at TIMESTAMP,
    revoked_at TIMESTAMP,
    last_seen_at TIMESTAMP,
    last_sync_at TIMESTAMP
);

CREATE INDEX IF NOT EXISTS idx_replication_nodes_trust ON replication_nodes(trust_state);

-- Replication credentials are deliberately separate from client credentials.
CREATE TABLE IF NOT EXISTS node_credentials (
    id TEXT PRIMARY KEY,
    node_id TEXT NOT NULL,
    token_prefix TEXT NOT NULL UNIQUE,
    verifier TEXT NOT NULL,
    -- Key that signs UDP push datagrams, derived from the token apart from
    -- the verifier. Whoever reads this column can sign UDP hints for the
    -- node. NULL for credentials issued before it existed (no UDP push).
    push_key TEXT,
    created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    last_used_at TIMESTAMP,
    expires_at TIMESTAMP,
    revoked_at TIMESTAMP,
    FOREIGN KEY (node_id) REFERENCES replication_nodes(id)
);

CREATE INDEX IF NOT EXISTS idx_node_credentials_node ON node_credentials(node_id);

CREATE TABLE IF NOT EXISTS node_project_access (
    node_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    granted_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    revoked_at TIMESTAMP,
    PRIMARY KEY (node_id, project_id),
    FOREIGN KEY (node_id) REFERENCES replication_nodes(id)
);

CREATE INDEX IF NOT EXISTS idx_node_project_access_project
    ON node_project_access(project_id, revoked_at);

CREATE TABLE IF NOT EXISTS security_audit_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    actor_member_id TEXT,
    actor_client_id TEXT,
    event_type TEXT NOT NULL,
    subject_type TEXT NOT NULL,
    subject_id TEXT NOT NULL,
    details TEXT NOT NULL DEFAULT '{}',
    created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (actor_member_id) REFERENCES team_members(id),
    FOREIGN KEY (actor_client_id) REFERENCES clients(id)
);

CREATE INDEX IF NOT EXISTS idx_security_audit_created ON security_audit_log(created_at DESC);

CREATE INDEX IF NOT EXISTS idx_sync_log_timestamp ON sync_log(synced_at DESC);
CREATE INDEX IF NOT EXISTS idx_cross_project_refs_source ON cross_project_refs(source_project, source_node_name);

CREATE VIEW IF NOT EXISTS v_global_nodes_with_project AS
SELECT
    g.id as global_id,
    g.project_id,
    p.name as project_name,
    p.path as project_path,
    g.node_type,
    g.name as node_name,
    g.file_path,
    g.content_hash,
    g.synced_at
FROM global_nodes g
JOIN projects p ON g.project_id = p.id;

CREATE VIEW IF NOT EXISTS v_shared_knowledge_summary AS
SELECT
    sk.content_hash,
    sk.node_type,
    sk.name as node_name,
    sk.projects as project_names
FROM shared_knowledge sk;

-- Current local standalone identity; no token or environment-secret values.
CREATE TABLE IF NOT EXISTS local_replication_status (
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    node_id TEXT NOT NULL,
    role TEXT NOT NULL CHECK(role IN ('primary', 'replica')),
    primary_url TEXT,
    last_sync_at TIMESTAMP,
    sync_state TEXT NOT NULL DEFAULT 'configured'
);

-- Public MCP export metadata. Credentials and server grants are never stored here.
CREATE TABLE IF NOT EXISTS remote_mcp_publishers (
    id TEXT PRIMARY KEY,
    public_origin TEXT NOT NULL,
    oauth_issuer TEXT NOT NULL,
    resource TEXT NOT NULL,
    label TEXT NOT NULL,
    config_fingerprint TEXT NOT NULL,
    client_registrations TEXT NOT NULL DEFAULT '{}',
    configured_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS remote_mcp_publications (
    id TEXT PRIMARY KEY,
    publisher_id TEXT NOT NULL REFERENCES remote_mcp_publishers(id) ON DELETE CASCADE,
    remote_project_id TEXT NOT NULL,
    canonical_project_root TEXT NOT NULL,
    project_label TEXT NOT NULL,
    endpoint_url TEXT NOT NULL,
    UNIQUE(publisher_id, remote_project_id)
);
CREATE INDEX IF NOT EXISTS idx_remote_mcp_root ON remote_mcp_publications(canonical_project_root);
CREATE TABLE IF NOT EXISTS remote_mcp_runtime_leases (
    publisher_id TEXT PRIMARY KEY REFERENCES remote_mcp_publishers(id) ON DELETE CASCADE,
    instance_id TEXT NOT NULL,
    config_fingerprint TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    last_heartbeat_at INTEGER NOT NULL,
    stopped_at INTEGER
);
-- Removed rows retain their revoked identity so bootstrap registration cannot restore access.
CREATE TABLE IF NOT EXISTS removed_replication_nodes (
    node_id TEXT PRIMARY KEY REFERENCES replication_nodes(id) ON DELETE CASCADE
);
