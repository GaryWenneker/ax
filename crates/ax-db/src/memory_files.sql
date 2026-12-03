-- One row per (path, memory) for the paths in memories.files, so "memories
-- that touched this file" is an index lookup. Without it the lookup ran
-- json_each over every memory: 0.8 s per file at 428k memories.
-- Triggers keep it in step with memories.files; malformed JSON is skipped
-- instead of failing the write. (iif, not CASE: the migration splitter pairs
-- BEGIN with every END.)
CREATE TABLE IF NOT EXISTS memory_files (
    path TEXT NOT NULL,
    memory_id TEXT NOT NULL,
    PRIMARY KEY (path, memory_id)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS idx_memory_files_memory ON memory_files(memory_id);

DROP TRIGGER IF EXISTS memory_files_ai;
DROP TRIGGER IF EXISTS memory_files_ad;
DROP TRIGGER IF EXISTS memory_files_au;

CREATE TRIGGER memory_files_ai AFTER INSERT ON memories BEGIN
    INSERT OR IGNORE INTO memory_files(path, memory_id)
    SELECT f.value, NEW.id
    FROM json_each(iif(json_valid(NEW.files), NEW.files, '[]')) AS f
    WHERE f.type = 'text';
END;

CREATE TRIGGER memory_files_ad AFTER DELETE ON memories BEGIN
    DELETE FROM memory_files WHERE memory_id = OLD.id;
END;

CREATE TRIGGER memory_files_au AFTER UPDATE OF files, id ON memories BEGIN
    DELETE FROM memory_files WHERE memory_id = OLD.id;
    INSERT OR IGNORE INTO memory_files(path, memory_id)
    SELECT f.value, NEW.id
    FROM json_each(iif(json_valid(NEW.files), NEW.files, '[]')) AS f
    WHERE f.type = 'text';
END;

DELETE FROM memory_files;
INSERT OR IGNORE INTO memory_files(path, memory_id)
SELECT f.value, m.id
FROM memories AS m,
     json_each(iif(json_valid(m.files), m.files, '[]')) AS f
WHERE f.type = 'text';
