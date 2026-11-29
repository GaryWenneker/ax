-- The hash of the policy file of an agent as Ax last wrote or read it. Ax
-- writes, replaces or removes that file only while it still has this hash.
ALTER TABLE policy_agents ADD COLUMN file_hash TEXT;
