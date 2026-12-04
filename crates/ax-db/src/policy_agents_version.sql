-- The version of an agent definition (agent-orchestration-overhaul SPEC-04
-- R6): it starts at 1 and goes up when the content of the agent changes.
-- Runs record the version of the agent they ran.
ALTER TABLE policy_agents ADD COLUMN version INTEGER NOT NULL DEFAULT 1;
