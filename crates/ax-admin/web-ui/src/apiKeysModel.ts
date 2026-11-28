// What the API keys section of Settings knows without React: how an
// `ax_api_keys` answer reads, which access level a key has, and which
// changes the connected credential may make.

export interface ApiKeyRow {
  id: string;
  projects: string[];
  write: boolean;
  admin: boolean;
  /** The server lets this credential change or remove the key. */
  editable: boolean;
  /** The key this connection was made with. */
  current: boolean;
}

export interface ApiKeysData {
  keys: ApiKeyRow[];
  project: string;
  /** False when the server has no configuration file to save to. */
  writable: boolean;
  can: { write: boolean; admin: boolean };
}

/** A key as it is shown once, right after it was created. */
export interface CreatedKey {
  id: string;
  key: string;
}

export type Level = 'read' | 'write' | 'admin';

export const LEVELS: readonly { id: Level; label: string; about: string }[] = [
  { id: 'read', label: 'Read', about: 'Search, explore and recall. Changes nothing.' },
  { id: 'write', label: 'Read & write', about: 'Also remembers, and saves rules and specs.' },
  { id: 'admin', label: 'Admin', about: 'Also re-indexes, changes settings, and manages people and keys.' },
];

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string => (typeof v === 'string' ? v : '');

/** Reads an `ax_api_keys` answer. `null` when it is not one. */
export function parseApiKeys(raw: unknown): ApiKeysData | null {
  if (!isRecord(raw) || !Array.isArray(raw.keys) || !isRecord(raw.can)) return null;
  return {
    keys: raw.keys.filter(isRecord).filter((k) => text(k.id)).map((k) => ({
      id: text(k.id),
      projects: Array.isArray(k.projects) ? k.projects.filter((p): p is string => typeof p === 'string') : [],
      write: k.write === true,
      // The server never has admin without write; a row that claims it is shown as it would work.
      admin: k.admin === true && k.write === true,
      editable: k.editable === true,
      current: k.current === true,
    })),
    project: text(raw.project),
    writable: raw.writable === true,
    can: { write: raw.can.write === true, admin: raw.can.admin === true },
  };
}

/** The new key in a `create` answer, or `null`. */
export function createdKey(raw: unknown): CreatedKey | null {
  if (!isRecord(raw)) return null;
  const key = text(raw.key);
  const id = text(raw.id);
  return key && id ? { id, key } : null;
}

export function levelOf(key: Pick<ApiKeyRow, 'write' | 'admin'>): Level {
  return key.admin ? 'admin' : key.write ? 'write' : 'read';
}

export function grantsOf(level: Level): { write: boolean; admin: boolean } {
  return { write: level !== 'read', admin: level === 'admin' };
}

export function levelLabel(level: Level): string {
  return LEVELS.find((l) => l.id === level)?.label ?? level;
}

/** Why this key cannot be changed from here, or `null` when it can. */
export function lockReason(data: ApiKeysData, key: ApiKeyRow): string | null {
  if (!data.writable) return 'This server was not started from a configuration file, so its keys cannot be changed here.';
  if (key.projects.length !== 1 || key.projects[0] !== data.project) {
    return 'This key also covers other projects. Change it in the server\'s configuration file.';
  }
  if ((key.admin && !data.can.admin) || (key.write && !data.can.write)) return 'This key can do more than your own connection.';
  if (!key.editable) return 'The server does not let this connection change this key.';
  return null;
}

/**
 * Whether `level` may be chosen: nobody hands out more than they hold, and
 * the key of this connection keeps its admin grant. `key` is absent for a new key.
 */
export function mayChoose(data: ApiKeysData, level: Level, key?: ApiKeyRow): boolean {
  if (!data.writable) return false;
  if (key && lockReason(data, key)) return false;
  const { write, admin } = grantsOf(level);
  if ((admin && !data.can.admin) || (write && !data.can.write)) return false;
  if (key?.current && key.admin && !admin) return false;
  return true;
}

/** The current key cannot be removed, and a locked key not at all. */
export function mayRemove(data: ApiKeysData, key: ApiKeyRow): boolean {
  return !key.current && lockReason(data, key) === null;
}

/** What is wrong with the id of a new key, or `null`. */
export function keyIdProblem(id: string, existing: readonly ApiKeyRow[]): string | null {
  if (!id) return 'Enter a name for the key.';
  if (id.length > 64) return 'Use at most 64 characters.';
  if (!/^[A-Za-z0-9_-]+$/.test(id)) return 'Use letters, digits, - and _ only.';
  if (existing.some((k) => k.id === id)) return 'A key with this name already exists.';
  return null;
}

/** Keys of this connection first, then by name; the order never jumps after a change. */
export function sorted(keys: readonly ApiKeyRow[]): ApiKeyRow[] {
  return [...keys].sort((a, b) => Number(b.current) - Number(a.current) || a.id.localeCompare(b.id));
}
