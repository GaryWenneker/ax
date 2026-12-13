/** The folder picker of Initialize a project: what AX Admin lists for one folder, and its path as steps. */

export interface PickedFolder { name: string; path: string; ax: boolean; git: boolean; hidden: boolean }

export interface FolderListing {
  path: string;
  parent: string | null;
  home: string | null;
  roots: string[];
  ax: boolean;
  git: boolean;
  folders: PickedFolder[];
  truncated: boolean;
}

const str = (v: unknown): string | null => (typeof v === 'string' && v ? v : null);

/** A listing from `/api/folders`, or null when it is not one. */
export function folderListingFrom(value: unknown): FolderListing | null {
  if (!value || typeof value !== 'object') return null;
  const d = value as Record<string, unknown>;
  const path = str(d.path);
  if (!path || !Array.isArray(d.folders)) return null;
  return {
    path,
    parent: str(d.parent),
    home: str(d.home),
    roots: Array.isArray(d.roots) ? d.roots.filter((r): r is string => typeof r === 'string') : [],
    ax: d.ax === true,
    git: d.git === true,
    truncated: d.truncated === true,
    folders: d.folders.flatMap((f) => {
      if (!f || typeof f !== 'object') return [];
      const e = f as Record<string, unknown>;
      const name = str(e.name);
      const p = str(e.path);
      return name && p ? [{ name, path: p, ax: e.ax === true, git: e.git === true, hidden: e.hidden === true }] : [];
    }),
  };
}

/** The steps of `path` to click back to: `/Users/me/io` → `/`, `Users`, `me`, `io`; `C:\Users\me` → `C:\`, `Users`, `me`. */
export function crumbsOf(path: string, home: string | null = null): { label: string; path: string }[] {
  const all = allCrumbsOf(path);
  // Inside the home folder the steps start at `~`, as a terminal shows them.
  const at = home ? all.findIndex((c) => c.path === home.replace(/[\\/]+$/, '')) : -1;
  return at > 0 ? [{ label: '~', path: all[at]!.path }, ...all.slice(at + 1)] : all;
}

function allCrumbsOf(path: string): { label: string; path: string }[] {
  const windows = /^[A-Za-z]:[\\/]/.test(path) || path.startsWith('\\\\');
  const sep = windows ? '\\' : '/';
  const parts = path.split(/[\\/]+/).filter(Boolean);
  if (windows) {
    const [drive, ...rest] = parts;
    if (!drive) return [];
    const root = `${drive}\\`;
    return [{ label: root, path: root }, ...rest.map((label, i) => ({ label, path: `${drive}\\${rest.slice(0, i + 1).join(sep)}` }))];
  }
  return [{ label: '/', path: '/' }, ...parts.map((label, i) => ({ label, path: `/${parts.slice(0, i + 1).join('/')}` }))];
}

/** `path` with the home folder as `~`, for a short label. */
export function tilde(path: string, home: string | null): string {
  if (!home) return path;
  if (path === home) return '~';
  return path.startsWith(`${home}/`) || path.startsWith(`${home}\\`) ? `~${path.slice(home.length)}` : path;
}

/** Folders whose name or path holds `query` (case ignored); all of them for an empty query. */
export function filterFolders(folders: readonly PickedFolder[], query: string): PickedFolder[] {
  const q = query.trim().toLowerCase();
  return q ? folders.filter((f) => f.name.toLowerCase().includes(q)) : [...folders];
}
