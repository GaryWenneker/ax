// How an `ax_history` answer reads for the History page: what was done in a
// period, day by day, or the turns, commits and chats about one topic.

import { cleanMarkupTitle } from './taggedTextModel.ts';
import { WRAPPER_TAG, readableLine, unwrapMessage } from './envelopeModel.ts';

/** Text that carries an envelope or a wrapper tag, as its human text; other text as it is. */
function clean(text: string): string {
  if (!WRAPPER_TAG.test(text) && !text.startsWith('This session is being continued')) return text;
  const opened = unwrapMessage(text);
  return opened.text || readableLine(text);
}

export interface HistoryTurn {
  atMs: number;
  turn: string;
  request: string;
  answer: string | null;
}

export interface HistoryChat {
  project: string;
  session: string;
  title: string | null;
  agent: string | null;
  sourceDir: string | null;
  turns: HistoryTurn[];
}

export interface HistoryCommit {
  atMs: number;
  hash: string;
  subject: string;
  folder: string | null;
  /** The git remote of the repository it was read from (no credentials), for its page on the forge. */
  remote?: string | null;
}

/** One day of an overview: its chats (with the turns of that day) and commits. */
export interface HistoryDay {
  /** YYYY-MM-DD in local time. */
  day: string;
  chats: HistoryChat[];
  commits: HistoryCommit[];
  requests: number;
}

export interface HistoryEntry {
  atMs: number;
  kind: string;
  id: string;
  title: string;
  outcome: string | null;
  files: string[];
  commits: string[];
}

export interface ChatHit {
  atMs: number;
  project: string;
  session: string;
  kind: string;
  snippet: string;
}

export type HistoryAnswer =
  | { kind: 'overview'; sinceMs: number; untilMs: number; days: HistoryDay[] }
  | { kind: 'search'; entries: HistoryEntry[]; chats: ChatHit[] };

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const str = (v: unknown): string => (typeof v === 'string' ? v : '');
const strOrNull = (v: unknown): string | null => (typeof v === 'string' && v !== '' ? v : null);
const num = (v: unknown): number => (typeof v === 'number' && Number.isFinite(v) ? v : 0);
const list = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const strings = (v: unknown): string[] => list(v).filter((x): x is string => typeof x === 'string');

/** A local calendar day as YYYY-MM-DD. */
export function dayOf(ms: number): string {
  const d = new Date(ms);
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

function chatFrom(raw: unknown): HistoryChat | null {
  if (!isRecord(raw)) return null;
  // Requests and titles without envelopes (relay, wake, task notification): clean text everywhere.
  const turns = list(raw.turns).filter(isRecord).map((t) => ({ atMs: num(t.atMs), turn: str(t.turn), request: clean(str(t.request)), answer: strOrNull(t.answer) }));
  return { project: str(raw.project), session: str(raw.session), title: strOrNull(clean(str(raw.title))), agent: strOrNull(raw.agent), sourceDir: strOrNull(raw.sourceDir), turns };
}

/** Chats and commits grouped per local day, newest day first; a chat that ran on several days shows on each with that day's turns. */
export function groupByDay(chats: readonly HistoryChat[], commits: readonly HistoryCommit[]): HistoryDay[] {
  const days = new Map<string, HistoryDay>();
  const day = (key: string) => {
    let d = days.get(key);
    if (!d) { d = { day: key, chats: [], commits: [], requests: 0 }; days.set(key, d); }
    return d;
  };
  for (const chat of chats) {
    const perDay = new Map<string, HistoryTurn[]>();
    for (const turn of chat.turns) {
      const key = dayOf(turn.atMs);
      perDay.set(key, [...(perDay.get(key) ?? []), turn]);
    }
    for (const [key, turns] of perDay) {
      const d = day(key);
      d.chats.push({ ...chat, turns: [...turns].sort((a, b) => b.atMs - a.atMs) });
      d.requests += turns.length;
    }
  }
  for (const commit of commits) day(dayOf(commit.atMs)).commits.push(commit);
  const latest = (c: HistoryChat) => Math.max(0, ...c.turns.map((t) => t.atMs));
  for (const d of days.values()) {
    d.chats.sort((a, b) => latest(b) - latest(a));
    d.commits.sort((a, b) => b.atMs - a.atMs);
  }
  return [...days.values()].sort((a, b) => b.day.localeCompare(a.day));
}

/** Reads the answer. `null` when it is not one. */
export function parseHistory(raw: unknown): HistoryAnswer | null {
  if (!isRecord(raw)) return null;
  if (Array.isArray(raw.chats) && ('sinceMs' in raw || Array.isArray(raw.commits)) && !Array.isArray(raw.entries)) {
    const chats = list(raw.chats).map(chatFrom).filter((c): c is HistoryChat => c !== null);
    const commits = list(raw.commits).filter(isRecord).map((c) => ({ atMs: num(c.atMs), hash: str(c.hash), subject: str(c.subject), folder: strOrNull(c.folder), remote: strOrNull(c.remote) ?? strOrNull(raw.remote) }));
    return { kind: 'overview', sinceMs: num(raw.sinceMs), untilMs: num(raw.untilMs), days: groupByDay(chats, commits) };
  }
  if (Array.isArray(raw.entries)) {
    const entries = list(raw.entries).filter(isRecord).map((e) => ({
      atMs: num(e.atMs ?? e.at_ms), kind: str(e.kind), id: str(e.id), title: clean(str(e.title)), outcome: strOrNull(e.outcome), files: strings(e.files), commits: strings(e.commits),
    }));
    const chats = list(raw.chats).filter(isRecord).map((c) => ({ atMs: num(c.atMs ?? c.at_ms), project: str(c.project), session: str(c.session), kind: str(c.kind), snippet: clean(str(c.snippet)) }));
    return { kind: 'search', entries, chats };
  }
  return null;
}

/** The periods the page offers, with the words ax reads (English and Dutch work alike). */
export const PERIODS = ['all', 'today', 'yesterday', 'this week', 'last week', 'last 30 days', 'this month', 'last month', 'custom'] as const;
export type Period = typeof PERIODS[number];

const DAY_MS = 86_400_000;

/** The first day "All time" covers: before any ax history. */
export const ALL_START = '2000-01-01';

/** Empty windows in a row after which "All time" stops reading older weeks. */
export const EMPTY_WINDOWS_TO_STOP = 12;

/** The since/until a call sends for a period; nothing for "All time". */
export function periodArgs(period: Period, start: string, end: string): Record<string, string> {
  return period === 'all' ? {} : { since: start, until: end };
}

/** The first local day a period covers, for paging it in windows. */
export function periodStart(period: Period, now: number, from: string): string {
  const d = new Date(now);
  const midnight = new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const monday = midnight - ((d.getDay() + 6) % 7) * DAY_MS;
  switch (period) {
    case 'all': return ALL_START;
    case 'today': return dayOf(midnight);
    case 'yesterday': return dayOf(midnight - DAY_MS);
    case 'this week': return dayOf(monday);
    case 'last week': return dayOf(monday - 7 * DAY_MS);
    case 'last 30 days': return dayOf(midnight - 29 * DAY_MS);
    case 'this month': return dayOf(new Date(d.getFullYear(), d.getMonth(), 1).getTime());
    case 'last month': return dayOf(new Date(d.getFullYear(), d.getMonth() - 1, 1).getTime());
    case 'custom': return from || dayOf(midnight - 6 * DAY_MS);
  }
}

/** The last local day a period covers. */
export function periodEnd(period: Period, now: number, to: string): string {
  const d = new Date(now);
  const midnight = new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const monday = midnight - ((d.getDay() + 6) % 7) * DAY_MS;
  switch (period) {
    case 'yesterday': return dayOf(midnight - DAY_MS);
    case 'last week': return dayOf(monday - DAY_MS);
    case 'last month': return dayOf(new Date(d.getFullYear(), d.getMonth(), 0).getTime());
    case 'custom': return to || dayOf(midnight);
    default: return dayOf(midnight);
  }
}

/** Days a page of the overview reads at once; older windows follow while scrolling. */
export const WINDOW_DAYS = 7;

/** The window of `WINDOW_DAYS` days that ends on `end`, not before `start`; `next` is the end of the window after it, or null. */
export function windowOf(start: string, end: string): { since: string; until: string; next: string | null } {
  const endMs = Date.parse(`${end}T12:00:00`);
  const startMs = Date.parse(`${start}T12:00:00`);
  const sinceMs = Math.max(startMs, endMs - (WINDOW_DAYS - 1) * DAY_MS);
  const since = dayOf(sinceMs);
  const next = sinceMs > startMs ? dayOf(sinceMs - DAY_MS) : null;
  return { since, until: end, next };
}

/** How many windows of `WINDOW_DAYS` days the period from `start` to `end` holds: the rows of its one scrollbar. */
export function windowCount(start: string, end: string): number {
  const days = Math.round((Date.parse(`${end}T12:00:00`) - Date.parse(`${start}T12:00:00`)) / DAY_MS) + 1;
  return Math.max(1, Math.ceil(days / WINDOW_DAYS));
}

/** Window `index` of the period, counted from its end (0 is the newest), as since and until days. */
export function windowAt(start: string, end: string, index: number): { since: string; until: string } {
  const endMs = Date.parse(`${end}T12:00:00`) - index * WINDOW_DAYS * DAY_MS;
  const startMs = Date.parse(`${start}T12:00:00`);
  return { since: dayOf(Math.max(startMs, endMs - (WINDOW_DAYS - 1) * DAY_MS)), until: dayOf(endMs) };
}

/** The filters the page sends with every call, left out when empty. */
export function filterArgs(f: { agent: string; folder: string; commit: string; session: string }): Record<string, string> {
  const out: Record<string, string> = {};
  if (f.agent.trim()) out.agent = f.agent.trim();
  if (f.folder.trim()) out.folder = f.folder.trim();
  if (f.commit.trim()) out.commit = f.commit.trim();
  if (f.session.trim()) out.fromSession = f.session.trim();
  return out;
}

/** The folder a path ends in, for a short label. */
export function folderName(path: string | null): string {
  if (!path) return '';
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? path;
}

/** One memory a free-text search found: a decision, fix, lesson, or an agent turn. */
export interface MemoryHit {
  id: string;
  kind: string;
  title: string;
  excerpt: string;
  createdAt: number | null;
  /** Found by meaning (semantic search), not only by its words. */
  byMeaning: boolean;
}

/** The matches of an `ax_recall` answer. */
export function parseRecall(raw: unknown): MemoryHit[] {
  if (!isRecord(raw)) return [];
  return list(raw.matches).filter(isRecord).map((m) => {
    const why = isRecord(m.why) ? m.why : null;
    const signals = why ? strings(why.signals) : strings(m.signals);
    const created = typeof m.createdAt === 'number' ? m.createdAt : null;
    return {
      id: str(m.id), kind: str(m.kind), title: clean(str(m.title)) || str(m.id), excerpt: clean(str(m.excerpt)),
      createdAt: created === null ? null : created < 1e12 ? created * 1000 : created,
      byMeaning: signals.includes('semantic'),
    };
  }).filter((m) => m.id !== '');
}

const PERIOD_WORDS = /\b(vandaag|gisteren|eergisteren|deze week|vorige week|afgelopen week|deze maand|vorige maand|afgelopen maand|afgelopen \d+ dagen|laatste \d+ dagen|today|yesterday|this week|last week|past week|this month|last month|past month|(last|past) \d+ days)\b/i;
const QUESTION_WORDS = /^(wat|wie|wanneer|waarom|hoe|welke|waar|heb|hebben|is|zijn|kun|kan|what|who|when|why|how|which|where|did|do|does|have|has|is|are|can)\b/i;

/** The text names a period ("gisteren", "last week"); the server reads the period from it. */
export function namesPeriod(text: string): boolean {
  return PERIOD_WORDS.test(text);
}

/** The text reads as a question or a sentence, not a name to look up. */
export function isQuestion(text: string): boolean {
  const t = text.trim();
  if (!t) return false;
  if (t.endsWith('?') || namesPeriod(t) || QUESTION_WORDS.test(t)) return true;
  return t.split(/\s+/).length >= 4;
}

// ---------- The timeline of one day ----------

/** One row on a day's timeline: a chat, a single commit, or a burst of commits in a row. */
export type TimelineItem =
  | { kind: 'chat'; atMs: number; chat: HistoryChat }
  | { kind: 'commit'; atMs: number; commit: HistoryCommit }
  | { kind: 'burst'; atMs: number; firstMs: number; commits: HistoryCommit[] };

/** Commits in a row, with no chat between them, that fold into one burst. */
export const BURST_MIN = 3;

/**
 * A day's chats and commits on one timeline, newest first. A chat stands at its
 * latest request. `BURST_MIN` or more commits in a row with no chat between
 * them fold into one burst.
 */
export function timelineOf(day: HistoryDay, burstMin = BURST_MIN): TimelineItem[] {
  const chats = day.chats.map((chat) => ({ kind: 'chat' as const, atMs: Math.max(0, ...chat.turns.map((t) => t.atMs)), chat }));
  const commits = day.commits.map((commit) => ({ kind: 'commit' as const, atMs: commit.atMs, commit }));
  // A chat sorts before a commit at the same moment: the work led to the commit.
  const all = [...chats, ...commits].sort((a, b) => b.atMs - a.atMs || (a.kind === b.kind ? 0 : a.kind === 'chat' ? -1 : 1));
  const out: TimelineItem[] = [];
  let run: HistoryCommit[] = [];
  const flush = () => {
    if (run.length >= burstMin) out.push({ kind: 'burst', atMs: run[0]!.atMs, firstMs: run[run.length - 1]!.atMs, commits: run });
    else for (const commit of run) out.push({ kind: 'commit', atMs: commit.atMs, commit });
    run = [];
  };
  for (const item of all) {
    if (item.kind === 'commit') { run.push(item.commit); continue; }
    flush();
    out.push(item);
  }
  flush();
  return out;
}

/** The repositories a burst of commits went to, by folder name, most commits first. */
export function burstRepos(commits: readonly HistoryCommit[]): string[] {
  const counts = new Map<string, number>();
  for (const c of commits) {
    const name = folderName(c.folder);
    if (name) counts.set(name, (counts.get(name) ?? 0) + 1);
  }
  return [...counts.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0])).map(([name]) => name);
}

/** Within this long after a chat's last request, a commit in its folder counts as following from it. */
export const FOLLOW_MS = 3 * 3_600_000;

/**
 * The commits that followed a chat: made in the chat's folder (or with no folder
 * known), from its first request until `FOLLOW_MS` after its last; newest first.
 */
export function commitsAfterChat(chat: HistoryChat, commits: readonly HistoryCommit[]): HistoryCommit[] {
  if (chat.turns.length === 0) return [];
  const times = chat.turns.map((t) => t.atMs);
  const from = Math.min(...times);
  const until = Math.max(...times) + FOLLOW_MS;
  const folder = folderName(chat.sourceDir ?? chat.project);
  return commits
    .filter((c) => c.atMs >= from && c.atMs <= until && (!c.folder || !folder || folderName(c.folder) === folder))
    .sort((a, b) => b.atMs - a.atMs);
}

/** True when a line the server sent was cut: it ends in an ellipsis or fills the line limit. */
export function looksClipped(text: string | null, limit = 160): boolean {
  if (!text) return false;
  const t = text.trimEnd();
  return t.endsWith('…') || t.endsWith('...') || t.length >= limit - 2;
}

/** "Today", "Yesterday", or null for an older day, relative to `now`. */
export function relativeDay(day: string, now: number): string | null {
  if (day === dayOf(now)) return 'Today';
  if (day === dayOf(now - DAY_MS)) return 'Yesterday';
  return null;
}

/**
 * What a request row says. A request is shown as written; a request that is only
 * a client wrapper (`<task-notification>`) gets a clean title. Without request
 * text the answer's first sentence is the title, with "no request recorded"
 * muted beside it, and the answer goes on from there.
 */
export function turnHeadline(turn: { request: string; answer: string | null }): { title: string; note: string | null; answer: string | null } {
  const request = turn.request.trim();
  const answer = turn.answer?.trim() || null;
  if (request) {
    const clean = cleanMarkupTitle(request);
    return { title: clean ? clean.title : turn.request, note: null, answer };
  }
  if (!answer) return { title: 'No request recorded', note: null, answer: null };
  const flat = answer.replace(/\s+/g, ' ');
  const end = /[.!?](\s|$)/.exec(flat);
  let title = end && end.index < 140 ? flat.slice(0, end.index + 1) : flat.slice(0, 120);
  let rest = flat.slice(title.length).trim();
  if (!end || end.index >= 140) {
    // No sentence end close by: cut at a word and go on with "…".
    const cut = title.lastIndexOf(' ');
    if (flat.length > 120 && cut > 60) { title = `${title.slice(0, cut)}…`; rest = `…${flat.slice(cut + 1)}`; }
  }
  return { title, note: 'no request recorded', answer: rest || null };
}
