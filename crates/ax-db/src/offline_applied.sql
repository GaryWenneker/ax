-- One row per offline spool event (.ax/offline) that changed this database.
-- Written in the same transaction as the change, so a second delivery of the
-- same event is recognised (same content_hash: already imported, another
-- hash: the event id was reused, a conflict).
CREATE TABLE IF NOT EXISTS offline_applied (
  event_id TEXT PRIMARY KEY,
  content_hash TEXT NOT NULL,
  event_type TEXT NOT NULL,
  project_id TEXT NOT NULL,
  stream_id TEXT NOT NULL DEFAULT '',
  sequence INTEGER NOT NULL DEFAULT 0,
  canonical_ids TEXT NOT NULL DEFAULT '{}',
  applied_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_offline_applied_stream ON offline_applied(stream_id, sequence);
