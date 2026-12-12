// One git commit as AX Admin shows it, like a git UI: header, message, trailers,
// diffstat and the changed files as a tree with git colours. Read from
// `ax_history id=<hash>` or from a commit memory's body (older memories get the
// same view). Pure, so it is tested with node.

export type FileStatus = 'A' | 'M' | 'D' | 'R' | 'C' | 'T';

export interface CommitFile {
  path: string;
  oldPath: string | null;
  /** null when the source does not say (a commit memory lists only line counts). */
  status: FileStatus | null;
  added: number;
  removed: number;
  binary: boolean;
}

export interface Trailer {
  key: string;
  name: string;
  email: string | null;
}

export interface CommitView {
  hash: string;
  short: string;
  subject: string;
  /** The message after the subject, trailers taken out. */
  body: string;
  trailers: Trailer[];
  author: string | null;
  atMs: number | null;
  files: CommitFile[];
  /** Files a commit memory left out ("and 4 more"). */
  moreFiles: number;
  diff: string | null;
  diffChars: number;
  truncated: boolean;
  remote: string | null;
  /** The turn memory that made it, when a commit memory names one. */
  turn: string | null;
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const str = (v: unknown): string => (typeof v === 'string' ? v : '');
const num = (v: unknown): number => (typeof v === 'number' && Number.isFinite(v) ? v : 0);
const STATUSES: readonly string[] = ['A', 'M', 'D', 'R', 'C', 'T'];

const TRAILER = /^([A-Z][A-Za-z-]*(?:-by|-By|-to|-To)|Signed-off-by|Co-authored-by|Reviewed-by|Acked-by|Tested-by|Reported-by|Helped-by):\s*(.+?)\s*$/;

/** Splits `Co-Authored-By: Name <mail>` and other trailers off the end of a message. */
export function splitTrailers(message: string): { body: string; trailers: Trailer[] } {
  const lines = message.replace(/\r\n/g, '\n').split('\n');
  const trailers: Trailer[] = [];
  const keep: string[] = [];
  for (const line of lines) {
    const m = TRAILER.exec(line.trim());
    if (m) {
      const who = /^(.*?)\s*<([^>]+)>$/.exec(m[2]!);
      trailers.push({ key: m[1]!, name: (who ? who[1]! : m[2]!).trim(), email: who ? who[2]! : null });
    } else {
      keep.push(line);
    }
  }
  return { body: keep.join('\n').replace(/\n{3,}/g, '\n\n').trim(), trailers };
}

/** `ax_history id=<hash>`: the commit, or null when the answer holds none. */
export function parseCommitDetail(raw: unknown): CommitView | null {
  const c = isRecord(raw) && isRecord(raw.commit) ? raw.commit : null;
  if (!c || !str(c.hash)) return null;
  const changes = Array.isArray(c.changes) ? c.changes.filter(isRecord) : [];
  const files: CommitFile[] = changes.length > 0
    ? changes.map((f) => ({
      path: str(f.path), oldPath: str(f.oldPath) || null,
      status: STATUSES.includes(str(f.status)) ? (str(f.status) as FileStatus) : null,
      added: num(f.added), removed: num(f.removed), binary: f.binary === true,
    }))
    : (Array.isArray(c.files) ? c.files : []).filter((f): f is string => typeof f === 'string').map((path) => ({ path, oldPath: null, status: null, added: 0, removed: 0, binary: false }));
  const { body, trailers } = splitTrailers(str(c.body));
  return {
    hash: str(c.hash), short: str(c.short) || str(c.hash).slice(0, 7), subject: str(c.subject), body, trailers,
    author: str(c.author) || null, atMs: num(c.atMs) || null, files, moreFiles: 0,
    diff: typeof c.diff === 'string' ? c.diff : null, diffChars: num(c.diffChars), truncated: c.truncated === true,
    remote: str(c.remote) || null, turn: null,
  };
}

/** A commit memory's body (`Commit: <hash> (date)`, `Changed files (n):`, `- +7 -2 path`, `- binary path`). */
export function isCommitMemory(body: string): boolean {
  return /(^|\n)Commit: [0-9a-f]{7,64}\b/.test(body);
}

/** Reads a commit memory into the same view; null when it is not one. `when` is the memory's date. */
export function parseCommitMemory(title: string, body: string, when: number | null = null): CommitView | null {
  const text = body.replace(/\r\n/g, '\n');
  const at = text.search(/(^|\n)Commit: [0-9a-f]{7,64}\b/);
  if (at < 0) return null;
  const message = text.slice(0, at).trim();
  const details = text.slice(at).trim();
  const head = /Commit: ([0-9a-f]{7,64})(?: \(([^)]*)\))?/.exec(details)!;
  const hash = head[1]!;
  const turn = /\nTurn: (\S+)/.exec(details)?.[1] ?? null;
  const files: CommitFile[] = [];
  let moreFiles = 0;
  for (const line of details.split('\n')) {
    const l = line.trim();
    let m = /^- \+(\d+) -(\d+) (.+)$/.exec(l);
    if (m) { files.push({ path: m[3]!, oldPath: null, status: null, added: Number(m[1]), removed: Number(m[2]), binary: false }); continue; }
    m = /^- binary (.+)$/.exec(l);
    if (m) { files.push({ path: m[1]!, oldPath: null, status: null, added: 0, removed: 0, binary: true }); continue; }
    m = /^- and (\d+) more$/.exec(l);
    if (m) moreFiles = Number(m[1]);
  }
  const lines = (message || title).split('\n');
  const subject = (lines[0] ?? title).trim() || title;
  const { body: rest, trailers } = splitTrailers(lines.slice(1).join('\n'));
  const dated = head[2] ? Date.parse(head[2].replace(' ', 'T')) : NaN;
  return {
    hash, short: hash.slice(0, 7), subject, body: rest, trailers, author: null,
    atMs: Number.isFinite(dated) ? dated : when, files, moreFiles, diff: null, diffChars: 0, truncated: false, remote: null, turn,
  };
}

/** Total lines added and removed. */
export function diffStat(files: readonly CommitFile[]): { added: number; removed: number } {
  return files.reduce((t, f) => ({ added: t.added + f.added, removed: t.removed + f.removed }), { added: 0, removed: 0 });
}

/** The five blocks of a diffstat bar, like git's: green for added, red for removed, grey for the rest. */
export function statBlocks(added: number, removed: number, blocks = 5): ('add' | 'del' | 'none')[] {
  const total = added + removed;
  if (total === 0) return Array(blocks).fill('none');
  let a = Math.round((added / total) * blocks);
  if (added > 0 && a === 0) a = 1;
  if (removed > 0 && a === blocks) a = blocks - 1;
  return [...Array(a).fill('add'), ...Array(blocks - a).fill('del')];
}

/** What a status letter means. */
export function statusName(s: FileStatus | null): string {
  switch (s) {
    case 'A': return 'added';
    case 'D': return 'deleted';
    case 'R': return 'renamed';
    case 'C': return 'copied';
    case 'T': return 'type changed';
    case 'M': return 'modified';
    default: return 'changed';
  }
}

// ---------- The file tree ----------

export type CommitTreeRow =
  | { kind: 'folder'; key: string; depth: number; path: string; label: string; open: boolean; files: number; added: number; removed: number }
  | { kind: 'file'; key: string; depth: number; name: string; file: CommitFile };

interface Node { name: string; path: string; dirs: Map<string, Node>; files: CommitFile[] }

/**
 * The changed files as tree rows: folders first, then files, by name; a folder
 * with one subfolder and no files of its own is shown as one row ("src/ui").
 * Folders in `closed` show no children.
 */
export function commitTreeRows(files: readonly CommitFile[], closed: ReadonlySet<string> = new Set()): CommitTreeRow[] {
  const root: Node = { name: '', path: '', dirs: new Map(), files: [] };
  for (const f of files) {
    const parts = f.path.split('/');
    let node = root;
    for (const part of parts.slice(0, -1)) {
      const path = node.path ? `${node.path}/${part}` : part;
      let next = node.dirs.get(part);
      if (!next) { next = { name: part, path, dirs: new Map(), files: [] }; node.dirs.set(part, next); }
      node = next;
    }
    node.files.push(f);
  }
  const totals = (n: Node): { files: number; added: number; removed: number } => {
    let t = { files: n.files.length, ...diffStat(n.files) };
    for (const d of n.dirs.values()) { const s = totals(d); t = { files: t.files + s.files, added: t.added + s.added, removed: t.removed + s.removed }; }
    return t;
  };
  const rows: CommitTreeRow[] = [];
  const walk = (n: Node, depth: number) => {
    for (const d of [...n.dirs.values()].sort((a, b) => a.name.localeCompare(b.name))) {
      let dir = d;
      let label = d.name;
      while (dir.files.length === 0 && dir.dirs.size === 1) {
        dir = [...dir.dirs.values()][0]!;
        label = `${label}/${dir.name}`;
      }
      const open = !closed.has(dir.path);
      rows.push({ kind: 'folder', key: `d:${dir.path}`, depth, path: dir.path, label, open, ...totals(dir) });
      if (open) walk(dir, depth + 1);
    }
    for (const f of [...n.files].sort((a, b) => a.path.localeCompare(b.path))) {
      rows.push({ kind: 'file', key: `f:${f.path}`, depth, name: f.path.split('/').pop() ?? f.path, file: f });
    }
  };
  walk(root, 0);
  return rows;
}

/** The part of a whole-commit diff that is about one file. */
export function fileDiff(diff: string, path: string): string | null {
  const parts = diff.split(/(?=^diff --git )/m);
  const hit = parts.find((p) => {
    const head = p.split('\n', 1)[0] ?? '';
    return head.endsWith(` b/${path}`) || head.includes(` a/${path} `);
  });
  return hit ? hit.trimEnd() : null;
}
