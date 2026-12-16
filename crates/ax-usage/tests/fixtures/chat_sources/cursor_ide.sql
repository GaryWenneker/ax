CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);
INSERT INTO ItemTable VALUES ('cursorAuth/accessToken', 'SECRET_TOOL_INPUT');
CREATE TABLE cursorDiskKV (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);
CREATE TABLE composerHeaders (composerId TEXT PRIMARY KEY, workspaceId TEXT, createdAt INTEGER, lastUpdatedAt INTEGER, isArchived INTEGER, isSubagent INTEGER, recency INTEGER, checkpointAt INTEGER, value TEXT, subagentTypeName TEXT);
INSERT INTO composerHeaders VALUES ('ide-1', 'ws', 1796200000000, 1796200100000, 0, 0, 0, 0, '{"name":"Tidy the README","workspaceIdentifier":{"id":"ws","uri":{"fsPath":"/work/app","scheme":"file"}}}', NULL);
INSERT INTO composerHeaders VALUES ('ide-sub', 'ws', 1796200000000, 1796200100000, 0, 1, 0, 0, '{"name":"sub"}', 'explore');
INSERT INTO cursorDiskKV VALUES ('composerData:ide-1', '{"composerId":"ide-1","name":"Tidy the README","createdAt":1796200000000,"fullConversationHeadersOnly":[{"bubbleId":"b1","type":1},{"bubbleId":"b2","type":2},{"bubbleId":"b3","type":2},{"bubbleId":"b4","type":1},{"bubbleId":"b5","type":2}]}');
INSERT INTO cursorDiskKV VALUES ('bubbleId:ide-1:b1', '{"type":1,"text":"Tidy the README","createdAt":"2026-12-03T08:00:00.000Z","toolResults":["TOOL_RESULT_TEXT"]}');
INSERT INTO cursorDiskKV VALUES ('bubbleId:ide-1:b2', '{"type":2,"text":"","allThinkingBlocks":["THINKING_TEXT"],"toolFormerData":{"params":"SECRET_TOOL_INPUT"},"createdAt":"2026-12-03T08:00:03.000Z"}');
INSERT INTO cursorDiskKV VALUES ('bubbleId:ide-1:b3', '{"type":2,"text":"The README is tidy.","createdAt":"2026-12-03T08:00:09.000Z"}');
INSERT INTO cursorDiskKV VALUES ('bubbleId:ide-1:b4', '{"type":1,"text":"Add a badge","createdAt":"2026-12-03T08:01:00.000Z"}');
INSERT INTO cursorDiskKV VALUES ('bubbleId:ide-1:b5', '{"type":2,"text":"Badge added.","createdAt":"2026-12-03T08:01:05.000Z"}');
INSERT INTO cursorDiskKV VALUES ('composerData:ide-sub', '{"composerId":"ide-sub","fullConversationHeadersOnly":[{"bubbleId":"s1","type":1}]}');
INSERT INTO cursorDiskKV VALUES ('bubbleId:ide-sub:s1', '{"type":1,"text":"SUBAGENT_PROMPT","createdAt":"2026-12-03T08:00:04.000Z"}')
