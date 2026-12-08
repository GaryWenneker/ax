import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';

/** How long a story's own write waits for the server's write lock: the server's own busy timeout. */
export const AX_DB_BUSY_MS = 15_000;

/**
 * The project's store, opened by a story that seeds or reads it while the server runs. The server
 * writes to the same file (the scheduler, run events), so a write here waits for its lock instead of
 * failing at once with "database is locked" (node:sqlite's default busy timeout is 0; fix batch 11).
 */
export function openAxDb(projectDir: string): DatabaseSync {
  return new DatabaseSync(path.join(projectDir, '.ax', 'ax.db'), { timeout: AX_DB_BUSY_MS });
}
