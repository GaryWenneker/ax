CREATE TABLE sessions (id TEXT PRIMARY KEY, cwd TEXT, repository TEXT, host_type TEXT, branch TEXT, summary TEXT, agent_name TEXT, agent_description TEXT, created_at TEXT, updated_at TEXT);
CREATE TABLE turns (id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT NOT NULL, turn_index INTEGER NOT NULL, user_message TEXT, assistant_response TEXT, timestamp TEXT, UNIQUE(session_id, turn_index));
CREATE TABLE checkpoints (id INTEGER PRIMARY KEY, session_id TEXT, body TEXT);
INSERT INTO sessions VALUES ('shim-1', '/work/app', 'me/app', 'vscode', 'main', 'Explain the cache', NULL, NULL, '2026-12-03T08:00:00.000Z', '2026-12-03T08:02:00.000Z');
INSERT INTO turns (session_id, turn_index, user_message, assistant_response, timestamp) VALUES ('shim-1', 0, 'Explain the cache layer', 'It keeps file tokens per process.', '2026-12-03T08:00:00.000Z');
INSERT INTO turns (session_id, turn_index, user_message, assistant_response, timestamp) VALUES ('shim-1', 1, 'And the eviction?', NULL, '2026-12-03T08:02:00.000Z');
INSERT INTO checkpoints VALUES (1, 'shim-1', 'CHECKPOINT_TEXT');
