// What the Vault folders section of Settings knows without React: how the
// answers of `ax_vault_folders` read, and what is asked before a change.

export interface VaultFolder {
  name: string;
  /** The folder's absolute path on the server machine. */
  path: string;
  /** Its text files are imported as memories. */
  index: boolean;
  /** The folder is still there. */
  exists: boolean;
}

export interface SyncReport {
  added: number;
  updated: number;
  removed: number;
  skipped: number;
}

export interface Question {
  title: string;
  message: string;
  confirm: string;
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string => (typeof v === 'string' ? v : '');
const count = (v: unknown): number | null => (typeof v === 'number' && Number.isInteger(v) && v >= 0 ? v : null);

/** Reads the folders of an answer, sorted by name. `null` when it is not one. */
export function parseFolders(raw: unknown): VaultFolder[] | null {
  if (!isRecord(raw) || !Array.isArray(raw.folders)) return null;
  return raw.folders
    .filter(isRecord)
    .filter((f) => text(f.name))
    .map((f) => ({ name: text(f.name), path: text(f.path), index: f.index === true, exists: f.exists === true }))
    .sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: 'base' }));
}

/** The import report of an answer, or `null` when it holds none. */
export function parseReport(raw: unknown): SyncReport | null {
  if (!isRecord(raw) || !isRecord(raw.report)) return null;
  const { added, updated, removed, skipped } = raw.report;
  const report = { added: count(added), updated: count(updated), removed: count(removed), skipped: count(skipped) };
  return Object.values(report).every((n) => n !== null) ? (report as SyncReport) : null;
}

export function reportSummary(report: SyncReport): string {
  const parts = [
    report.added > 0 ? `${report.added} added` : '',
    report.updated > 0 ? `${report.updated} updated` : '',
    report.removed > 0 ? `${report.removed} removed` : '',
    report.skipped > 0 ? `${report.skipped} skipped (too large or unreadable)` : '',
  ].filter(Boolean);
  return parts.length > 0 ? `${parts.join(', ')}.` : 'Nothing changed.';
}

/** What is wrong with the name of a new folder, or `null`. The server checks again. */
export function nameProblem(name: string, existing: readonly VaultFolder[]): string | null {
  const trimmed = name.trim();
  if (!trimmed) return 'Enter a name for the folder.';
  if (trimmed.length > 32) return 'Use at most 32 characters.';
  if (!/^[A-Za-z0-9 _-]+$/.test(trimmed)) return 'Use letters, digits, spaces, - and _ only.';
  if (existing.some((f) => f.name.toLowerCase() === trimmed.toLowerCase())) return 'A folder with this name already exists.';
  return null;
}

/** What is wrong with the path of a new folder, or `null`. The server checks that it exists. */
export function pathProblem(path: string): string | null {
  const trimmed = path.trim();
  if (!trimmed) return 'Enter the path of the folder on the server machine.';
  const absolute = trimmed.startsWith('/') || /^[A-Za-z]:[\\/]/.test(trimmed) || trimmed.startsWith('\\\\');
  return absolute ? null : 'Enter an absolute path, such as /srv/notes or C:\\notes.';
}

export function addAsk(environment: string, _name: string, path: string): Question {
  return {
    title: `Import ${path} into ${environment}?`,
    message: `Every text file in that folder on the server machine becomes a memory that agents of ${environment} can find with recall. Add it without importing if you only want it listed.`,
    confirm: 'Add and import',
  };
}

export function indexOffAsk(environment: string, folder: VaultFolder): Question {
  return {
    title: `Stop importing ${folder.name}?`,
    message: `The memories that came from this folder are deleted from ${environment}. The folder itself is not touched.`,
    confirm: 'Stop importing',
  };
}

export function removeAsk(environment: string, folder: VaultFolder): Question {
  return {
    title: `Remove ${folder.name} from ${environment}?`,
    message: folder.index
      ? 'It leaves the list and the memories that came from it are deleted. The folder on the server machine is not touched.'
      : 'It leaves the list. The folder on the server machine is not touched.',
    confirm: 'Remove',
  };
}
