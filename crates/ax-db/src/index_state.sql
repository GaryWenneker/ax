-- Index generation (schema v47). One row: a random epoch chosen when the
-- table is created, and a counter that every insert, update or delete on
-- `files` bumps inside the same transaction. Epoch and generation together
-- fingerprint the whole index for the cost of one row; a rebuilt database
-- gets a new epoch, so a restarted counter never repeats a fingerprint.
CREATE TABLE IF NOT EXISTS index_state (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    epoch TEXT NOT NULL,
    generation INTEGER NOT NULL
);
INSERT OR IGNORE INTO index_state (id, epoch, generation)
VALUES (1, lower(hex(randomblob(8))), 0);
CREATE TRIGGER IF NOT EXISTS files_generation_ai AFTER INSERT ON files BEGIN
    UPDATE index_state SET generation = generation + 1 WHERE id = 1;
END;
CREATE TRIGGER IF NOT EXISTS files_generation_au AFTER UPDATE ON files BEGIN
    UPDATE index_state SET generation = generation + 1 WHERE id = 1;
END;
CREATE TRIGGER IF NOT EXISTS files_generation_ad AFTER DELETE ON files BEGIN
    UPDATE index_state SET generation = generation + 1 WHERE id = 1;
END;
