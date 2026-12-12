// The memories of one chat, as History shows them: the file changes as a small
// folder tree (changed files highlighted, the other files of those folders
// greyed out as "not included"), and the other memories as a short list with
// clean titles. Pure, so the tests run in node.

import { cleanMarkupTitle } from './taggedTextModel.ts';

export interface ChatMemoryInput {
  id: string;
  kind: string;
  title: string;
  summary?: string;
  files: readonly string[];
}

export interface ChangedFile {
  path: string;
  memoryId: string;
  /** Git's status letter (A, M, D, R…) when the source says it. */
  status?: string | null;
  /** Lines added and removed, when the source counts them. */
  added?: number | null;
  removed?: number | null;
}

/** The line counts of some files, or null when none of them is counted. */
export function lineSum(files: readonly ChangedFile[]): { added: number; removed: number } | null {
  let counted = false;
  let added = 0;
  let removed = 0;
  for (const f of files) {
    if (typeof f.added === 'number' || typeof f.removed === 'number') counted = true;
    added += f.added ?? 0;
    removed += f.removed ?? 0;
  }
  return counted ? { added, removed } : null;
}
export interface OtherMemory { id: string; kind: string; title: string; /** A session the memory's markup names, if any. */ session: string | null }

const normalise = (p: string) => p.replace(/\\/g, '/').replace(/^\.\//, '').replace(/\/+/g, '/').replace(/\/$/, '');

/** File changes apart from the other memories; one entry per file, the newest memory first wins. */
export function splitChatMemories(memories: readonly ChatMemoryInput[]): { files: ChangedFile[]; others: OtherMemory[] } {
  const files = new Map<string, ChangedFile>();
  const others: OtherMemory[] = [];
  for (const m of memories) {
    const changed = /^changed\s+(\S.*)$/.exec(m.title.trim());
    if (m.kind === 'file_change' || (changed && m.files.length <= 1)) {
      const paths = m.files.length > 0 ? m.files : changed ? [changed[1]!] : [];
      for (const raw of paths) {
        const path = normalise(raw.trim());
        if (path && !files.has(path)) files.set(path, { path, memoryId: m.id });
      }
      if (paths.length > 0) continue;
    }
    const clean = cleanMarkupTitle(m.title) ?? (m.summary ? cleanMarkupTitle(m.summary) : null);
    others.push({ id: m.id, kind: m.kind, title: clean?.title ?? m.title, session: clean?.session ?? null });
  }
  return { files: [...files.values()], others };
}

export interface TreeFolder {
  /** What the row says: one folder, or a chain of folders that hold nothing else ("crates/ax-admin/src"). */
  label: string;
  /** The folder's full path, '' for the root. */
  path: string;
  folders: TreeFolder[];
  files: ChangedFile[];
  /** Changed files in this folder and below. */
  changed: number;
  /** Their lines added and removed, null when no file is counted. */
  lines?: { added: number; removed: number } | null;
}

/** The changed files as a folder tree; a folder that only holds one folder is merged into it. */
export function buildChangedTree(files: readonly ChangedFile[]): TreeFolder {
  const root: TreeFolder = { label: '', path: '', folders: [], files: [], changed: 0 };
  for (const file of files) {
    const parts = file.path.split('/');
    let at = root;
    at.changed += 1;
    for (let i = 0; i < parts.length - 1; i++) {
      const path = parts.slice(0, i + 1).join('/');
      let next = at.folders.find((f) => f.path === path);
      if (!next) { next = { label: parts[i]!, path, folders: [], files: [], changed: 0 }; at.folders.push(next); }
      next.changed += 1;
      at = next;
    }
    at.files.push(file);
  }
  const tidy = (folder: TreeFolder): TreeFolder => {
    let f = folder;
    while (f.path !== '' && f.files.length === 0 && f.folders.length === 1) {
      const only = f.folders[0]!;
      f = { ...only, label: `${f.label}/${only.label}` };
    }
    const folders = f.folders.map(tidy);
    const all = (x: TreeFolder): ChangedFile[] => [...x.files, ...x.folders.flatMap(all)];
    return {
      ...f,
      lines: lineSum([...f.files, ...folders.flatMap(all)]),
      folders: folders.sort((a, b) => a.label.localeCompare(b.label)),
      files: [...f.files].sort((a, b) => a.path.localeCompare(b.path)),
    };
  };
  return tidy(root);
}

/** The indexed files by folder: folder path ('' for the root) → file names. */
export function folderListing(paths: readonly string[]): ReadonlyMap<string, readonly string[]> {
  const byDir = new Map<string, string[]>();
  for (const raw of paths) {
    const path = normalise(raw);
    const cut = path.lastIndexOf('/');
    const dir = cut < 0 ? '' : path.slice(0, cut);
    const list = byDir.get(dir);
    if (list) list.push(path.slice(cut + 1));
    else byDir.set(dir, [path.slice(cut + 1)]);
  }
  for (const list of byDir.values()) list.sort((a, b) => a.localeCompare(b));
  return byDir;
}

const baseName = (path: string) => path.slice(path.lastIndexOf('/') + 1);

/** The files of a folder that this chat did not change, by name. */
export function otherFiles(folder: Pick<TreeFolder, 'path' | 'files'>, listing: ReadonlyMap<string, readonly string[]>): string[] {
  const changed = new Set(folder.files.map((f) => baseName(f.path)));
  return (listing.get(folder.path) ?? []).filter((name) => !changed.has(name));
}

/** True when the listing is of the project the chat worked in: it holds at least one of the changed files. */
export function listingMatches(files: readonly ChangedFile[], listing: ReadonlyMap<string, readonly string[]>): boolean {
  return files.some((f) => {
    const cut = f.path.lastIndexOf('/');
    return (listing.get(cut < 0 ? '' : f.path.slice(0, cut)) ?? []).includes(baseName(f.path));
  });
}

export type TreeRow =
  | { kind: 'folder'; key: string; depth: number; folder: TreeFolder; open: boolean; total: number | null }
  | { kind: 'file'; key: string; depth: number; file: ChangedFile; name: string }
  | { kind: 'other'; key: string; depth: number; path: string; name: string }
  /** "Show N more" for the changed files (`what: 'changed'`) or the files not included (`what: 'others'`). */
  | { kind: 'more'; key: string; depth: number; folder: string; what: 'changed' | 'others'; hidden: number }
  /** The switch that shows the files of a folder this chat did not change; `count` is null until the listing is known. */
  | { kind: 'others'; key: string; depth: number; folder: string; count: number | null; open: boolean };

export interface TreeView {
  /** Folders that are closed (all start open). */
  closed: ReadonlySet<string>;
  /** Folders whose other files are shown. */
  othersOpen: ReadonlySet<string>;
  /** Folders whose lists are shown in full. */
  full: ReadonlySet<string>;
  /** The indexed files by folder, or null while unknown (or of another project). */
  listing: ReadonlyMap<string, readonly string[]> | null;
  /** False when no listing can be had: the switch to show other files is left out. */
  canList: boolean;
}

export const CHANGED_CAP = 40;
export const OTHERS_CAP = 15;

/** The rows the tree shows, in order. */
export function treeRows(root: TreeFolder, view: TreeView): TreeRow[] {
  const rows: TreeRow[] = [];
  const walk = (folder: TreeFolder, depth: number) => {
    for (const sub of folder.folders) {
      const open = !view.closed.has(sub.path);
      const total = view.listing ? (view.listing.get(sub.path)?.length ?? null) : null;
      rows.push({ kind: 'folder', key: `d:${sub.path}`, depth, folder: sub, open, total });
      if (open) walk(sub, depth + 1);
    }
    const full = view.full.has(folder.path);
    const shown = full ? folder.files : folder.files.slice(0, CHANGED_CAP);
    for (const file of shown) rows.push({ kind: 'file', key: `f:${file.path}`, depth, file, name: baseName(file.path) });
    if (shown.length < folder.files.length) rows.push({ kind: 'more', key: `m:${folder.path}:c`, depth, folder: folder.path, what: 'changed', hidden: folder.files.length - shown.length });
    if (folder.files.length === 0 || !view.canList) return;
    const others = view.listing ? otherFiles(folder, view.listing) : null;
    if (others && others.length === 0) return;
    const open = view.othersOpen.has(folder.path);
    rows.push({ kind: 'others', key: `o:${folder.path}`, depth, folder: folder.path, count: others?.length ?? null, open });
    if (!open || !others) return;
    const shownOthers = full ? others : others.slice(0, OTHERS_CAP);
    for (const name of shownOthers) {
      const path = folder.path ? `${folder.path}/${name}` : name;
      rows.push({ kind: 'other', key: `x:${path}`, depth, path, name });
    }
    if (shownOthers.length < others.length) rows.push({ kind: 'more', key: `m:${folder.path}:o`, depth, folder: folder.path, what: 'others', hidden: others.length - shownOthers.length });
  };
  walk(root, 0);
  return rows;
}

export type ChangedListRow =
  | { kind: 'file'; key: string; path: string; file: ChangedFile }
  | { kind: 'other'; key: string; path: string };

/**
 * The tree as a flat list: every changed file with its full path and, with
 * `withOthers` and a listing, the other files of those folders greyed out.
 * Sorted by path (all mixed) or by changes: the most changed lines first, the
 * files not included last, ties by path.
 */
export function changedListRows(files: readonly ChangedFile[], listing: ReadonlyMap<string, readonly string[]> | null, withOthers: boolean, sort: 'path' | 'changes'): ChangedListRow[] {
  const rows: ChangedListRow[] = files.map((file) => ({ kind: 'file', key: `f:${file.path}`, path: file.path, file }));
  if (withOthers && listing) {
    const dirs = new Map<string, ChangedFile[]>();
    for (const f of files) {
      const cut = f.path.lastIndexOf('/');
      const dir = cut < 0 ? '' : f.path.slice(0, cut);
      dirs.set(dir, [...(dirs.get(dir) ?? []), f]);
    }
    for (const [dir, inDir] of dirs) {
      for (const name of otherFiles({ path: dir, files: inDir }, listing)) {
        const path = dir ? `${dir}/${name}` : name;
        rows.push({ kind: 'other', key: `x:${path}`, path });
      }
    }
  }
  const byPath = new Intl.Collator('en', { numeric: true, sensitivity: 'base' });
  const weight = (r: ChangedListRow) => (r.kind === 'file' ? 1 + (r.file.added ?? 0) + (r.file.removed ?? 0) : 0);
  return rows.sort((a, b) => (sort === 'changes' ? weight(b) - weight(a) : 0) || byPath.compare(a.path, b.path));
}
