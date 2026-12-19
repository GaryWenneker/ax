/**
 * Where a shared global location may already be on this computer (`GET /api/shared-sources/suggestions`):
 * synced drives, and folders on them or in the home folder that hold rules, skills or agents.
 * The Sources blade offers them, so nobody has to type a path.
 */

export interface SyncedDrive { name: string; path: string }

export interface FoundLocation {
  name: string;
  path: string;
  drive: string | null;
  rules: number;
  skills: number;
  agents: number;
  git: boolean;
}

/** `scanned` is false while only the drives are listed: AX Admin reads inside them when asked (a macOS privacy prompt may follow). */
export interface SourceSuggestions { drives: SyncedDrive[]; folders: FoundLocation[]; partial: boolean; scanned: boolean }

const str = (v: unknown): string | null => (typeof v === 'string' && v ? v : null);
const count = (v: unknown): number => (typeof v === 'number' && Number.isFinite(v) && v > 0 ? Math.floor(v) : 0);

export function suggestionsFrom(value: unknown): SourceSuggestions {
  const d = value && typeof value === 'object' ? (value as Record<string, unknown>) : {};
  const drives = (Array.isArray(d.drives) ? d.drives : []).flatMap((v): SyncedDrive[] => {
    const o = v && typeof v === 'object' ? (v as Record<string, unknown>) : {};
    const name = str(o.name);
    const path = str(o.path);
    return name && path ? [{ name, path }] : [];
  });
  const folders = (Array.isArray(d.folders) ? d.folders : []).flatMap((v): FoundLocation[] => {
    const o = v && typeof v === 'object' ? (v as Record<string, unknown>) : {};
    const name = str(o.name);
    const path = str(o.path);
    if (!name || !path) return [];
    return [{ name, path, drive: str(o.drive), rules: count(o.rules), skills: count(o.skills), agents: count(o.agents), git: o.git === true }];
  });
  return { drives, folders, partial: d.partial === true, scanned: d.scanned === true };
}

const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? '' : 's'}`;

/** "3 rules, 1 skill" for what a found folder holds. */
export function contentsText(f: Pick<FoundLocation, 'rules' | 'skills' | 'agents'>): string {
  const parts = [
    f.rules > 0 ? plural(f.rules, 'rule') : null,
    f.skills > 0 ? plural(f.skills, 'skill') : null,
    f.agents > 0 ? plural(f.agents, 'agent') : null,
  ].filter((p): p is string => p !== null);
  return parts.length > 0 ? parts.join(', ') : 'Empty';
}

const norm = (p: string) => p.replace(/[\\/]+$/, '');

/** The found folders that are not a registered location yet. */
export function notRegistered(found: readonly FoundLocation[], registered: readonly { path: string }[]): FoundLocation[] {
  const known = new Set(registered.map((r) => norm(r.path)));
  return found.filter((f) => !known.has(norm(f.path)));
}

/** True when the text is a git address rather than a folder. */
export function isGitAddress(text: string): boolean {
  const t = text.trim();
  return /^(git@|ssh:\/\/|git:\/\/|https?:\/\/)/.test(t) || /\.git$/.test(t);
}
