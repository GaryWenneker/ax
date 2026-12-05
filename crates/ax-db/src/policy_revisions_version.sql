-- The agent version each revision holds (agent-orchestration-overhaul SPEC-04
-- R6): runs record the version they ran, and history and restore name it.
-- Revisions of rules and skills keep NULL.
ALTER TABLE policy_revisions ADD COLUMN version INTEGER;
-- Existing agent revisions are numbered oldest first.
UPDATE policy_revisions SET version = (
    SELECT COUNT(*) FROM policy_revisions AS older
    WHERE older.kind = 'agent' AND older.item_id = policy_revisions.item_id
      AND (older.created_at < policy_revisions.created_at
           OR (older.created_at = policy_revisions.created_at AND older.id <= policy_revisions.id))
) WHERE kind = 'agent';
-- The current version is at least the number of the newest revision.
UPDATE policy_agents SET version = MAX(version, (
    SELECT COALESCE(MAX(r.version), 0) FROM policy_revisions AS r
    WHERE r.kind = 'agent' AND r.item_id = policy_agents.name
));
CREATE INDEX IF NOT EXISTS idx_policy_revisions_agent_version
    ON policy_revisions (kind, item_id, version);
