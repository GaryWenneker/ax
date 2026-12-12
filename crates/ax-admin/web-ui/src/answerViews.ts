// The structured part of an answer about a period: rows built only from ax's own data
// (the period's chats and commits), shown by components (answer/PeriodAnswerView) as a
// table, a list of threads or a tree. Nothing is invented: a field ax does not have stays
// null and its component leaves it out. Pure, so it is tested with node.

import { findRefs, remoteToWeb, type RepoWeb } from './refLinks.ts';
import type { HistoryChat, HistoryDay } from './historyModel.ts';

export type Shape = 'table' | 'list' | 'tree';

/** A pull request a commit names, with its state when the commit itself shows it. */
export interface PrRef {
  n: number;
  url: string | null;
  /** "Merge pull request #N" is a merge commit: merged. Otherwise ax does not know. */
  state: 'merged' | null;
}

export interface ChatRow {
  kind: 'chat';
  id: string;
  day: string;
  atMs: number;
  firstMs: number;
  title: string;
  session: string;
  agent: string | null;
  folder: string | null;
  /** The last request, one line, as the row's subtitle. */
  subtitle: string | null;
  turns: { atMs: number; request: string; answer: string | null }[];
}

export interface CommitRow {
  kind: 'commit';
  id: string;
  day: string;
  atMs: number;
  hash: string;
  subject: string;
  folder: string | null;
  repo: RepoWeb | null;
  prs: PrRef[];
}

export type PeriodRow = ChatRow | CommitRow;

const oneLine = (s: string) => s.replace(/\s+/g, ' ').trim();
const clip = (s: string, n: number) => (s.length > n ? `${s.slice(0, n - 1)}…` : s);

/** The pull requests a commit subject names; "Merge pull request #N" is known merged. */
export function prsOf(subject: string, repo: RepoWeb | null): PrRef[] {
  const merge = /^Merge pull request #(\d+)/i.exec(subject.trim());
  const out: PrRef[] = [];
  for (const ref of findRefs(subject, repo)) {
    if (ref.kind !== 'pr') continue;
    const n = Number(ref.number);
    if (!Number.isFinite(n) || out.some((p) => p.n === n)) continue;
    out.push({ n, url: ref.url ?? null, state: merge && Number(merge[1]) === n ? 'merged' : null });
  }
  return out;
}

function chatRow(c: HistoryChat, day: string): ChatRow {
  const turns = [...c.turns].sort((a, b) => a.atMs - b.atMs);
  const last = turns[turns.length - 1];
  const raw = c.title || last?.request || '';
  return {
    kind: 'chat',
    id: `chat|${c.project}|${c.session}|${day}`,
    day,
    atMs: last?.atMs ?? 0,
    firstMs: turns[0]?.atMs ?? 0,
    title: clip(oneLine(raw), 140) || c.session,
    session: c.session,
    agent: c.agent || null,
    folder: (c.sourceDir ?? c.project) || null,
    subtitle: last?.request && oneLine(last.request) !== oneLine(raw) ? clip(oneLine(last.request), 160) : null,
    turns: turns.map((t) => ({ atMs: t.atMs, request: t.request, answer: t.answer })),
  };
}

/** Every chat and commit of the period as rows, newest first. */
export function periodRows(days: readonly HistoryDay[]): PeriodRow[] {
  const rows: PeriodRow[] = [];
  for (const d of days) {
    for (const c of d.chats) rows.push(chatRow(c, d.day));
    for (const c of d.commits) {
      const repo = remoteToWeb(c.remote ?? null);
      rows.push({ kind: 'commit', id: `commit|${c.hash}|${c.folder ?? ''}`, day: d.day, atMs: c.atMs, hash: c.hash, subject: c.subject, folder: c.folder, repo, prs: prsOf(c.subject, repo) });
    }
  }
  return rows.sort((a, b) => b.atMs - a.atMs);
}

export type SortKey = 'when' | 'what' | 'kind' | 'folder';

/** Rows sorted by a column; ties stay newest first. */
export function sortRows(rows: readonly PeriodRow[], key: SortKey, descending: boolean): PeriodRow[] {
  const text = (r: PeriodRow) => (key === 'what' ? (r.kind === 'chat' ? r.title : r.subject) : key === 'kind' ? r.kind : key === 'folder' ? (r.folder ?? '') : '');
  const out = [...rows].sort((a, b) => {
    const c = key === 'when' ? a.atMs - b.atMs : text(a).localeCompare(text(b), undefined, { sensitivity: 'base' }) || b.atMs - a.atMs;
    return descending ? -c : c;
  });
  return out;
}

/** The days of the rows as a tree: day → its chats (with their turns) and its commits. */
export function treeOf(rows: readonly PeriodRow[]): { day: string; chats: ChatRow[]; commits: CommitRow[] }[] {
  const days = new Map<string, { day: string; chats: ChatRow[]; commits: CommitRow[] }>();
  for (const r of rows) {
    const d = days.get(r.day) ?? { day: r.day, chats: [], commits: [] };
    if (r.kind === 'chat') d.chats.push(r); else d.commits.push(r);
    days.set(r.day, d);
  }
  return [...days.values()].sort((a, b) => b.day.localeCompare(a.day));
}

/** Pull requests of the rows, grouped by state: merged ones together, the rest apart. */
export function prGroups(rows: readonly PeriodRow[]): { merged: PrRef[]; other: PrRef[] } {
  const seen = new Map<number, PrRef>();
  for (const r of rows) if (r.kind === 'commit') for (const p of r.prs) {
    const had = seen.get(p.n);
    if (!had || (!had.state && p.state)) seen.set(p.n, p);
  }
  const all = [...seen.values()].sort((a, b) => b.n - a.n);
  return { merged: all.filter((p) => p.state === 'merged'), other: all.filter((p) => p.state !== 'merged') };
}

/** Which presentation a follow-up asks for: "in een tabel", "als lijst", "als boom". */
export function shapeAsk(question: string): Shape | null {
  if (/\b(boom|boomstructuur|tree)\b/i.test(question)) return 'tree';
  if (/\b(tabel|table|tabelvorm|kolommen|columns)\b/i.test(question)) return 'table';
  if (/\b(lijst(je)?|list|opsomming|bullets?)\b/i.test(question)) return 'list';
  return null;
}
