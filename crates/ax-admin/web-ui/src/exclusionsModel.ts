// What the index scan leaves out (`ax_files` with `action: "exclusions"`), for
// the Index & sync page. Each field is checked on its own; anything missing or
// malformed reads as empty rather than failing the card.

type Fields = Record<string, unknown>;
const fields = (v: unknown): Fields => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Fields) : {});
const str = (v: unknown): string => (typeof v === 'string' ? v : '');
const strings = (v: unknown): string[] => (Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string' && x.trim() !== '').map((x) => x.trim()) : []);
const unique = (list: string[]): string[] => [...new Set(list)];

export interface ConfiguredExclude {
  pattern: string;
  /** The file that sets it, as the server names it (`ax.json`, `~/.ax/config.json`). */
  source: string;
  /** The key in that file (`exclude`, `index.exclude`). */
  key: string;
}

export interface IgnoreFile {
  path: string;
  /** `gitignore`, `ignore`, `git-exclude` or `git-global`. */
  kind: string;
  patterns: string[];
  truncated: boolean;
}

export interface Exclusions {
  builtin: string[];
  dotDirsIndexed: string[];
  configured: ConfiguredExclude[];
  gitignore: { enabled: boolean; gitRoot: string; files: IgnoreFile[] };
  note: string;
}

/** Reads the `ax_files` exclusions answer; null when it has none of the expected parts. */
export function exclusionsFrom(structured: unknown): Exclusions | null {
  const f = fields(structured);
  if (!('builtin' in f) && !('configured' in f) && !('gitignore' in f)) return null;
  const configured: ConfiguredExclude[] = [];
  const seen = new Set<string>();
  for (const row of Array.isArray(f.configured) ? f.configured : []) {
    const r = typeof row === 'string' ? { pattern: row } : fields(row);
    const pattern = str(r.pattern).trim();
    if (!pattern) continue;
    const source = str(r.source) || 'ax.json';
    const id = `${source}\u0000${pattern}`;
    if (seen.has(id)) continue;
    seen.add(id);
    configured.push({ pattern, source, key: str(r.key) || 'exclude' });
  }
  const g = fields(f.gitignore);
  const files: IgnoreFile[] = [];
  for (const row of Array.isArray(g.files) ? g.files : []) {
    const r = fields(row);
    const path = str(r.path);
    if (!path) continue;
    files.push({ path, kind: str(r.kind) || 'gitignore', patterns: unique(strings(r.patterns)), truncated: r.truncated === true });
  }
  return {
    builtin: unique(strings(f.builtin)),
    dotDirsIndexed: unique(strings(f.dotDirsIndexed)),
    configured,
    gitignore: { enabled: g.enabled === true, gitRoot: str(g.gitRoot), files },
    note: str(f.note),
  };
}

/** Configured patterns grouped by the file that sets them, in first-seen order. */
export function configuredBySource(list: readonly ConfiguredExclude[]): { source: string; key: string; patterns: string[] }[] {
  const groups = new Map<string, { source: string; key: string; patterns: string[] }>();
  for (const c of list) {
    const g = groups.get(c.source) ?? { source: c.source, key: c.key, patterns: [] };
    g.patterns.push(c.pattern);
    groups.set(c.source, g);
  }
  return [...groups.values()];
}

const KIND_LABEL: Record<string, string> = {
  gitignore: '.gitignore',
  ignore: '.ignore',
  'git-exclude': '.git/info/exclude',
  'git-global': 'global git ignore',
};

export function ignoreKindLabel(kind: string): string {
  return KIND_LABEL[kind] ?? kind;
}

/** The path shown for an ignore file: relative to the git root when inside it. */
export function shortIgnorePath(path: string, gitRoot: string): string {
  const p = path.replace(/\\/g, '/');
  const root = gitRoot.replace(/\\/g, '/').replace(/\/+$/, '');
  if (root && p.startsWith(`${root}/`)) return p.slice(root.length + 1);
  return p;
}

/** Total number of rules that leave something out: built-in folders, configured patterns and ignore patterns. */
export function exclusionCount(e: Exclusions): number {
  const ignore = e.gitignore.files.reduce((n, f) => n + f.patterns.length, 0);
  return e.builtin.length + e.configured.length + ignore;
}
