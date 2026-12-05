-- A full-text index over turn memories only, for preflight's turn history.
-- Ranking the ~900 turns through memories_fts looked each turn up in an index
-- of every memory, and paid for the whole posting list of each query term:
-- terms such as "remote" or "server" sit in ~20k change records each, so one
-- turn search took 0.44-1.3 s at 428k memories. Over turns alone it takes
-- about 1 ms, and BM25 weighs terms by how rare they are among turns.
-- It keeps its own copy of the text (turns are few), so a 'delete' never needs
-- the old values. Triggers keep it in step with memories; a row whose kind is
-- no longer 'turn' leaves it, and the reader joins memories and checks the
-- kind, so a stale row can never surface.
CREATE VIRTUAL TABLE IF NOT EXISTS memories_turns_fts USING fts5(
    id,
    title,
    body,
    tags,
    search_text
);

DROP TRIGGER IF EXISTS memories_turns_fts_ai;
DROP TRIGGER IF EXISTS memories_turns_fts_ad;
DROP TRIGGER IF EXISTS memories_turns_fts_au;

CREATE TRIGGER memories_turns_fts_ai AFTER INSERT ON memories
WHEN NEW.kind = 'turn' BEGIN
    DELETE FROM memories_turns_fts WHERE rowid = NEW.rowid;
    INSERT INTO memories_turns_fts(rowid, id, title, body, tags, search_text)
    VALUES (NEW.rowid, NEW.id, NEW.title, NEW.body, NEW.tags, NEW.search_text);
END;

CREATE TRIGGER memories_turns_fts_ad AFTER DELETE ON memories
WHEN OLD.kind = 'turn' BEGIN
    DELETE FROM memories_turns_fts WHERE rowid = OLD.rowid;
END;

CREATE TRIGGER memories_turns_fts_au AFTER UPDATE OF id, kind, title, body, tags, search_text ON memories
WHEN OLD.kind = 'turn' OR NEW.kind = 'turn' BEGIN
    DELETE FROM memories_turns_fts WHERE rowid = OLD.rowid;
    INSERT INTO memories_turns_fts(rowid, id, title, body, tags, search_text)
    SELECT NEW.rowid, NEW.id, NEW.title, NEW.body, NEW.tags, NEW.search_text
    WHERE NEW.kind = 'turn';
END;

DELETE FROM memories_turns_fts;
INSERT INTO memories_turns_fts(rowid, id, title, body, tags, search_text)
SELECT rowid, id, title, body, tags, search_text FROM memories WHERE kind = 'turn';
