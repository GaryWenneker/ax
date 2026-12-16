// The indexed files (`ax_files`) as a folder tree for ax-admin, and the public
// symbols of one file (`ax_api` with the file path as module). Each field is
// checked on its own; rows without a path are left out.

import { sortRows } from './treeViewModel.ts';

type Fields = Record<string, unknown>;
const fields = (v: unknown): Fields => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Fields) : {});
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
const str = (v: unknown): string => (typeof v === 'string' ? v : '');
const pick = (f: Fields, ...keys: string[]): unknown => {
  for (const key of keys) if (f[key] !== undefined && f[key] !== null) return f[key];
  return undefined;
};
const millis = (v: unknown): number | null => {
  const n = num(v);
  if (n === null || n <= 0) return null;
  return n < 1e12 ? n * 1000 : n;
};

export interface ExtractionIssue {
  message: string;
  line: number | null;
  column: number | null;
  severity: string;
  code: string;
}

export interface IndexedFile {
  path: string;
  name: string;
  dir: string;
  language: string;
  size: number | null;
  modifiedAt: number | null;
  indexedAt: number | null;
  nodeCount: number | null;
  contentHash: string;
  issues: ExtractionIssue[];
}

const normalise = (p: string) => p.replace(/\\/g, '/').replace(/^\.\//, '').replace(/\/+/g, '/');

const issuesFrom = (list: unknown[]): ExtractionIssue[] => list.map(fields).map((e) => ({
  message: str(e.message),
  line: num(e.line),
  column: num(e.column),
  severity: str(e.severity) || 'error',
  code: str(e.code),
})).filter((e) => e.message);

function fileFrom(v: unknown): IndexedFile | null {
  const f = typeof v === 'string' ? { path: v } : fields(v);
  const path = normalise(str(pick(f, 'path', 'filePath', 'file_path')));
  if (!path) return null;
  const cut = path.lastIndexOf('/');
  const issues = Array.isArray(f.errors) ? issuesFrom(f.errors) : [];
  return {
    path,
    name: cut === -1 ? path : path.slice(cut + 1),
    dir: cut === -1 ? '' : path.slice(0, cut),
    language: str(f.language) || 'unknown',
    size: num(f.size),
    modifiedAt: millis(pick(f, 'modifiedAt', 'modified_at')),
    indexedAt: millis(pick(f, 'indexedAt', 'indexed_at')),
    nodeCount: num(pick(f, 'nodeCount', 'node_count')),
    contentHash: str(pick(f, 'contentHash', 'content_hash')),
    issues,
  };
}

const byPath = new Intl.Collator();

/** The arguments that ask for the whole list as one compact table; an older server ignores them and sends the plain list. */
export const FILES_TABLE_ARGS: Readonly<Record<string, unknown>> = Object.freeze({ action: 'table' });

/**
 * `ax_files` with `action: "table"`: `{ dirs, languages, rows, errors }`, where a
 * row is `[dir, name, language, size, nodeCount, modifiedAt, indexedAt, contentHash]`
 * and `dir` and `language` are positions in the two lists. Null when it is not a table.
 */
function filesFromTable(structured: unknown): IndexedFile[] | null {
  const f = fields(structured);
  if (!Array.isArray(f.rows) || !Array.isArray(f.dirs)) return null;
  const dirs = f.dirs.map((d) => normalise(str(d)).replace(/\/$/, ''));
  const languages = Array.isArray(f.languages) ? f.languages.map(str) : [];
  const errors = fields(f.errors);
  const seen = new Set<string>();
  const out: IndexedFile[] = [];
  f.rows.forEach((row: unknown, index: number) => {
    if (!Array.isArray(row)) return;
    const name = str(row[1]);
    const dir = dirs[num(row[0]) ?? -1];
    if (!name || dir === undefined) return;
    const path = dir ? `${dir}/${name}` : name;
    if (seen.has(path)) return;
    seen.add(path);
    const problems = errors[String(index)];
    out.push({
      path,
      name,
      dir,
      language: languages[num(row[2]) ?? -1] || 'unknown',
      size: num(row[3]),
      modifiedAt: millis(row[5]),
      indexedAt: millis(row[6]),
      nodeCount: num(row[4]),
      contentHash: str(row[7]),
      issues: Array.isArray(problems) ? issuesFrom(problems) : [],
    });
  });
  return out.sort((a, b) => byPath.compare(a.path, b.path));
}

/** `ax_files`: the compact table, `{ files: FileRecord[] }`, a bare array, or null when none is there. Sorted by path. */
export function filesFrom(structured: unknown): IndexedFile[] | null {
  const table = filesFromTable(structured);
  if (table) return table;
  const list = Array.isArray(structured) ? structured : fields(structured).files;
  if (!Array.isArray(list)) return null;
  const seen = new Set<string>();
  const out: IndexedFile[] = [];
  for (const raw of list) {
    const file = fileFrom(raw);
    if (file && !seen.has(file.path)) {
      seen.add(file.path);
      out.push(file);
    }
  }
  return out.sort((a, b) => byPath.compare(a.path, b.path));
}

/** Files whose path holds every word of `query` (any order, any case). */
export function filterFiles(files: readonly IndexedFile[], query: string, language = ''): IndexedFile[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return files.filter((f) => {
    if (language && f.language !== language) return false;
    const hay = f.path.toLowerCase();
    return words.every((w) => hay.includes(w));
  });
}

export interface TreeNode {
  /** Shown name; a folder chain with one child each is joined, e.g. "src/pages". */
  name: string;
  /** Full path, also the folder's key. The root's path is "". */
  path: string;
  kind: 'dir' | 'file';
  children: TreeNode[];
  file: IndexedFile | null;
  /** Files below this folder (1 for a file). */
  fileCount: number;
  nodeCount: number;
  size: number;
  issueCount: number;
}

function dirNode(name: string, path: string): TreeNode {
  return { name, path, kind: 'dir', children: [], file: null, fileCount: 0, nodeCount: 0, size: 0, issueCount: 0 };
}

/** Builds the folder tree: folders first, then files, both by name; single-child folder chains are joined. */
export function buildTree(files: readonly IndexedFile[]): TreeNode {
  const root = dirNode('', '');
  const dirs = new Map<string, TreeNode>([['', root]]);
  for (const file of files) {
    const parts = file.path.split('/');
    let parent = root;
    let at = '';
    for (const part of parts.slice(0, -1)) {
      at = at ? `${at}/${part}` : part;
      let dir = dirs.get(at);
      if (!dir) {
        dir = dirNode(part, at);
        dirs.set(at, dir);
        parent.children.push(dir);
      }
      parent = dir;
    }
    parent.children.push({
      name: file.name, path: file.path, kind: 'file', children: [], file,
      fileCount: 1, nodeCount: file.nodeCount ?? 0, size: file.size ?? 0, issueCount: file.issues.length,
    });
  }
  const finish = (node: TreeNode): void => {
    for (const child of node.children) if (child.kind === 'dir') finish(child);
    // Join "a" → "b" when "a" holds nothing but "b".
    node.children = node.children.map((child) => {
      let c = child;
      while (c.kind === 'dir' && c.children.length === 1 && c.children[0]?.kind === 'dir') {
        const only = c.children[0];
        c = { ...only, name: `${c.name}/${only.name}` };
      }
      return c;
    });
    node.children.sort((a, b) => (a.kind === b.kind ? byPath.compare(a.name, b.name) : a.kind === 'dir' ? -1 : 1));
    node.fileCount = 0;
    node.nodeCount = 0;
    node.size = 0;
    node.issueCount = 0;
    for (const child of node.children) {
      node.fileCount += child.fileCount;
      node.nodeCount += child.nodeCount;
      node.size += child.size;
      node.issueCount += child.issueCount;
    }
  };
  finish(root);
  return root;
}

export interface TreeRow {
  node: TreeNode;
  depth: number;
  open: boolean;
}

/** The rows a tree shows: children of open folders only, or every folder when `allOpen`. */
export function visibleRows(root: TreeNode, open: ReadonlySet<string>, allOpen = false): TreeRow[] {
  const rows: TreeRow[] = [];
  const walk = (node: TreeNode, depth: number) => {
    for (const child of node.children) {
      const isOpen = child.kind === 'dir' && (allOpen || open.has(child.path));
      rows.push({ node: child, depth, open: isOpen });
      if (isOpen) walk(child, depth + 1);
    }
  };
  walk(root, 0);
  return rows;
}

/** Every folder path on the way to `path`, so it can be shown open. */
export function ancestors(path: string): string[] {
  const parts = path.split('/');
  const out: string[] = [];
  for (let i = 1; i < parts.length; i += 1) out.push(parts.slice(0, i).join('/'));
  return out;
}

export interface LanguageCount {
  language: string;
  files: number;
}

export function languageCounts(files: readonly IndexedFile[]): LanguageCount[] {
  const counts = new Map<string, number>();
  for (const f of files) counts.set(f.language, (counts.get(f.language) ?? 0) + 1);
  return [...counts.entries()]
    .map(([language, n]) => ({ language, files: n }))
    .sort((a, b) => b.files - a.files || a.language.localeCompare(b.language));
}

const LANGUAGE_SLOT: Readonly<Record<string, number>> = {
  rust: 0, typescript: 1, tsx: 1, javascript: 2, jsx: 2, python: 3, go: 4, java: 5, kotlin: 5,
  markdown: 6, md: 6, json: 7, yaml: 7, toml: 7, astro: 8, html: 8, css: 9, scss: 9,
};

/** A stable colour slot 0–9 for a language, so it keeps its colour everywhere. "unknown" has none (-1). */
export function languageSlot(language: string): number {
  const key = language.toLowerCase();
  if (!key || key === 'unknown') return -1;
  const known = LANGUAGE_SLOT[key];
  if (known !== undefined) return known;
  let h = 0;
  for (const ch of key) h = (h * 31 + ch.charCodeAt(0)) >>> 0;
  return h % 10;
}

const EXT_ICON: Readonly<Record<string, string>> = {
  md: 'markdown', mdx: 'markdown', json: 'json', yaml: 'settings', yml: 'settings', toml: 'settings',
  png: 'file-media', jpg: 'file-media', jpeg: 'file-media', svg: 'file-media', gif: 'file-media', webp: 'file-media',
  pdf: 'file-pdf', zip: 'file-zip', gz: 'file-zip', lock: 'lock', txt: 'note', sh: 'terminal', css: 'symbol-color',
  html: 'code', xml: 'code', sql: 'database',
};

/** A codicon for a file, from its language and extension. */
export function fileIcon(file: Pick<IndexedFile, 'name' | 'language'>): string {
  const ext = file.name.includes('.') ? file.name.slice(file.name.lastIndexOf('.') + 1).toLowerCase() : '';
  const byExt = EXT_ICON[ext];
  if (byExt) return byExt;
  if (file.language && file.language !== 'unknown') return 'file-code';
  return 'file';
}

export interface FileSymbol {
  name: string;
  qualifiedName: string;
  kind: string;
  filePath: string;
  line: number | null;
  signature: string;
}

/** `ax_api`: `{ symbols: Node[] }`, only those defined in `path`, by line. */
export function fileSymbolsFrom(structured: unknown, path: string): FileSymbol[] | null {
  const list = fields(structured).symbols;
  if (!Array.isArray(list)) return null;
  const want = normalise(path);
  return list
    .map(fields)
    .map((n) => ({
      name: str(n.name),
      qualifiedName: str(pick(n, 'qualifiedName', 'qualified_name')),
      kind: str(n.kind),
      filePath: normalise(str(pick(n, 'filePath', 'file_path'))),
      line: num(pick(n, 'startLine', 'start_line')),
      signature: str(n.signature),
    }))
    .filter((s) => s.name && (!s.filePath || s.filePath === want || s.filePath.endsWith(`/${want}`) || want.endsWith(`/${s.filePath}`)))
    .sort((a, b) => (a.line ?? 0) - (b.line ?? 0) || a.name.localeCompare(b.name));
}

/** The rows of a long list that are on screen: `[start, end)` and the space the others would take. */
export interface RowWindow {
  start: number;
  end: number;
  before: number;
  after: number;
}

/** Below this many rows a list shows them all. */
export const WINDOW_FROM_ROWS = 200;

/** Which of `count` rows of `rowHeight` to show for a list scrolled to `scrollTop` in a view of `viewHeight`, with `overscan` rows around it. */
export function rowWindow(count: number, rowHeight: number, scrollTop: number, viewHeight: number, overscan = 12): RowWindow {
  if (count < WINDOW_FROM_ROWS || rowHeight <= 0) return { start: 0, end: count, before: 0, after: 0 };
  const first = Math.floor(Math.max(0, scrollTop) / rowHeight);
  const shown = Math.ceil(Math.max(viewHeight, rowHeight) / rowHeight);
  const start = Math.max(0, Math.min(count, first) - overscan);
  const end = Math.min(count, first + shown + overscan);
  return { start, end, before: start * rowHeight, after: (count - end) * rowHeight };
}

export type FileListSort = 'path' | 'symbols' | 'size' | 'problems';

/**
 * Every file of the tree as one flat list (the List view): one row per file at
 * depth 0, sorted by path or by a number, highest first, ties by path.
 */
export function listRows(root: TreeNode, sort: FileListSort = 'path'): TreeRow[] {
  const files: TreeNode[] = [];
  const walk = (node: TreeNode) => { for (const child of node.children) { if (child.kind === 'file') files.push(child); else walk(child); } };
  walk(root);
  const value = (n: TreeNode) => (sort === 'symbols' ? n.nodeCount : sort === 'size' ? n.size : sort === 'problems' ? n.issueCount : 0);
  return sortRows(files, sort, (n) => value(n)).map((node) => ({ node, depth: 0, open: false }));
}
