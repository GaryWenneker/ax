-- A provisional id an agent invented offline (prefix offline:) and the
-- canonical ax id it was given on import. The offline id stays as provenance,
-- and later events that name it resolve to the same canonical id.
CREATE TABLE IF NOT EXISTS offline_id_map (
  offline_id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  canonical_id TEXT NOT NULL,
  event_id TEXT NOT NULL,
  mapped_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_offline_id_map_canonical ON offline_id_map(canonical_id);
