// Memories and agent sessions as ax-admin shows them. Server answers are
// checked field by field; anything unexpected is left out, not guessed.

import { cleanTitle, readableLine, unwrapMessage, type EnvelopeKind } from './envelopeModel.ts';

type Fields = Record<string, unknown>;
import { UI_LOCALE } from './locale.ts';
import { openLinkFrom, type OpenLink } from './openLinkModel.ts';
const fields = (v: unknown): Fields => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Fields) : {});
const str = (v: unknown): string => (typeof v === 'string' ? v : '');
const strings = (v: unknown): string[] => (Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : []);
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
/** A number above zero, else null. */
const positive = (v: unknown): number | null => { const n = num(v); return n !== null && n > 0 ? n : null; };

/** Seconds or milliseconds since the epoch → milliseconds. */
export function toMs(v: unknown): number | null {
  const n = num(v);
  if (n === null || n <= 0) return null;
  return n < 1e12 ? n * 1000 : n;
}

export interface Memory {
  id: string;
  kind: string;
  title: string;
  summary: string;
  body: string | null;
  tags: string[];
  files: string[];
  confidence: number | null;
  source: string;
  enabled: boolean;
  tier: string;
  sessionId: string | null;
  createdAt: number | null;
  updatedAt: number | null;
}

export function memoryFrom(value: unknown): Memory | null {
  const f = fields(value);
  const id = str(f.id);
  if (!id) return null;
  const body = typeof f.body === 'string' ? f.body : null;
  // A turn kept from a wrapped message is titled by its human text (envelopeModel), never by a tag.
  const opened = body ? unwrapMessage(body) : null;
  const rawTitle = str(f.title) || (body ?? '').split('\n')[0]?.slice(0, 120) || id;
  const title = (opened?.kind ? cleanTitle(body!, 120) : null) ?? (readableLine(rawTitle, 120) || (opened?.kind ? `${opened.kind} message` : id));
  return {
    id,
    kind: str(f.kind) || 'note',
    title,
    summary: readableLine(opened?.kind && opened.text ? opened.text.replace(/\s+/g, ' ').slice(0, 200) : str(f.summary) || (body ? body.replace(/\s+/g, ' ').slice(0, 200) : ''), 200),
    body,
    tags: strings(f.tags),
    files: strings(f.files),
    confidence: num(f.confidence),
    source: str(f.source),
    enabled: f.enabled !== false,
    tier: str(f.tier),
    sessionId: str(f.sessionId ?? f.session_id) || null,
    createdAt: toMs(f.createdAt ?? f.created_at),
    updatedAt: toMs(f.updatedAt ?? f.updated_at),
  };
}

export interface MemoryPage {
  total: number;
  memories: Memory[];
}

/** `ax_memory_manage` list: `{ total, memories: [...] }`. */
export function memoryPageFrom(structured: unknown): MemoryPage {
  const f = fields(structured);
  const list = Array.isArray(f.memories) ? f.memories : [];
  const memories = list.map(memoryFrom).filter((m): m is Memory => m !== null);
  return { total: num(f.total) ?? memories.length, memories };
}

/** `ax_memory_manage` get: `{ memory: {...} }`. */
export function memoryOf(structured: unknown): Memory | null {
  return memoryFrom(fields(structured).memory);
}

/** Readable name of a memory tier. */
export function tierLabel(tier: string): string {
  return ({ t0: 'working', t1: 'recent', t2: 'long-term', t3: 'archive' } as Record<string, string>)[tier] ?? tier;
}

// ---------- Sessions ----------

export interface SessionCounts {
  facts: number;
  decisions: number;
  openQuestions: number;
  files: number;
  symbols: number;
}

/** Lifecycle state from the session registry; null from a server without one. */
export type SessionStatus = 'active' | 'completed' | 'interrupted' | 'abandoned';

const STATUSES: readonly SessionStatus[] = ['active', 'completed', 'interrupted', 'abandoned'];

function statusFrom(value: unknown): SessionStatus | null {
  return STATUSES.find((s) => s === value) ?? null;
}

/** Registry fields a list row and a session detail share. */
export interface SessionRegistry {
  status: SessionStatus | null;
  /** Where the session began: cli, mcp, hook, replica. */
  source: string;
  /** registered, recovered or replica. */
  origin: string;
  /** Provisional title from the first prompt, or the one given at start. */
  title: string;
  createdAt: number | null;
  completedAt: number | null;
  /** False when ax only knows the session from older records (repair registers it). */
  registered: boolean | null;
  specIds: string[];
  planIds: string[];
  warnings: string[];
  /** The link that opens the chat in its IDE, when the vendor has one (F-038). */
  openLink: OpenLink | null;
}

function registryFrom(f: Record<string, unknown>): SessionRegistry {
  return {
    status: statusFrom(f.status),
    source: str(f.source),
    origin: str(f.origin),
    title: readableLine(str(f.title)),
    createdAt: toMs(f.createdAt),
    completedAt: toMs(f.completedAt),
    registered: typeof f.registered === 'boolean' ? f.registered : null,
    specIds: strings(f.specIds),
    planIds: strings(f.planIds),
    warnings: strings(f.warnings),
    openLink: openLinkFrom(f),
  };
}

/** Badge tone for a session status. */
export function statusTone(status: SessionStatus | null): 'ok' | 'warn' | 'info' | undefined {
  if (status === 'active') return 'ok';
  if (status === 'interrupted' || status === 'abandoned') return 'warn';
  if (status === 'completed') return 'info';
  return undefined;
}

export interface SessionSummary extends SessionRegistry {
  id: string;
  objective: string;
  updatedAt: number | null;
  lastActivityAt: number | null;
  counts: SessionCounts;
  memories: number;
  calls: number | null;
  turns: number | null;
  /** Tokens ax put into this session's context; null when none or unknown. */
  contextTokens: number | null;
  /** False when the agent kept no notes; the session is known from its activity. */
  notes: boolean;
  agent: string;
  model: string;
}

/** The line a session is listed under: its objective, its title, else what is known about it. */
export function sessionTitle(s: Pick<SessionSummary, 'objective' | 'notes' | 'agent' | 'turns'> & { title?: string }): string {
  if (s.objective) return s.objective;
  if (s.title) return s.title;
  const who = s.agent ? `${s.agent} session` : 'Agent session';
  if (!s.notes) return s.turns ? `${who} · ${s.turns} ${s.turns === 1 ? 'turn' : 'turns'}, no notes` : `${who} without notes`;
  return 'No objective set';
}

export interface SessionDetail extends SessionRegistry {
  id: string;
  parentSessionId: string;
  externalChatId: string;
  objective: string;
  facts: string[];
  files: string[];
  symbols: string[];
  decisions: string[];
  openQuestions: string[];
  updatedAt: number | null;
  agent: string;
  model: string;
}

export interface SessionCall {
  tool: string;
  at: number | null;
  ok: boolean;
  durationMs: number | null;
}

export interface TurnTool {
  tool: string;
  count: number;
}

export interface TurnMemory {
  id: string;
  kind: string;
  title: string;
}

export interface SessionTurn {
  id: string;
  number: number | null;
  startedAt: number | null;
  /** Absent while the turn is still active. */
  endedAt: number | null;
  /** One-line prompt summary, when the prompt hook recorded one, without envelopes. */
  summary: string;
  /** The envelope the request came in ("Coordinator", "Task update", …), shown as a chip. */
  envelope: EnvelopeKind | null;
  /** The stored form when it differs from the clean summary; shown only when the turn is expanded. */
  raw: string | null;
  status: 'active' | 'finished' | 'failed';
  calls: number;
  tools: TurnTool[];
  memories: TurnMemory[];
  /** Tokens the calls of this turn put into the context; null when none or unknown. */
  contextTokens: number | null;
}

export function sessionTurnFrom(value: unknown): SessionTurn | null {
  const f = fields(value);
  const id = str(f.id);
  if (!id) return null;
  const tools = (Array.isArray(f.tools) ? f.tools : []).map((t) => {
    const tool = fields(t);
    return { tool: str(tool.tool), count: num(tool.count) ?? 1 };
  }).filter((t) => t.tool);
  const memories = (Array.isArray(f.memories) ? f.memories : []).map((m) => {
    const mem = fields(m);
    return { id: str(mem.id), kind: str(mem.kind) || 'note', title: readableLine(str(mem.title)) || str(mem.id) };
  }).filter((m) => m.id);
  return {
    id,
    number: num(f.number),
    startedAt: toMs(f.startedAt),
    endedAt: toMs(f.endedAt),
    // Clean text; the envelope as a chip; the stored form only for the expanded turn.
    summary: readableLine(str(f.summary)),
    envelope: (str(f.envelope) || unwrapMessage(str(f.summary)).kind || null) as EnvelopeKind | null,
    raw: str(f.raw) || (readableLine(str(f.summary)) !== str(f.summary).trim() ? str(f.summary) : null),
    status: f.status === 'active' ? 'active' : f.failed === true || f.state === 'failed' ? 'failed' : 'finished',
    calls: num(f.calls) ?? tools.reduce((sum, t) => sum + t.count, 0),
    tools,
    memories,
    contextTokens: positive(f.contextTokens),
  };
}

/** "45 s", "12 min", "2 h 5 min" for a span in ms; empty when unknown. */
export function turnDuration(turn: SessionTurn, now = Date.now()): string {
  if (turn.startedAt === null) return '';
  const end = turn.endedAt ?? (turn.status === 'active' ? now : null);
  if (end === null) return '';
  const s = Math.max(0, Math.round((end - turn.startedAt) / 1000));
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m} min`;
  const h = Math.floor(m / 60);
  return m % 60 ? `${h} h ${m % 60} min` : `${h} h`;
}

/** Short ax tool name for a chip: `ax_explore` → `explore`. */
export function toolLabel(tool: string): string {
  return tool.startsWith('ax_') ? tool.slice(3) : tool;
}

export function sessionSummaryFrom(value: unknown): SessionSummary | null {
  const f = fields(value);
  const id = str(f.id);
  if (!id) return null;
  const c = fields(f.counts);
  const count = (k: string) => num(c[k]) ?? 0;
  return {
    id,
    objective: readableLine(str(f.objective)),
    updatedAt: toMs(f.updatedAt),
    lastActivityAt: toMs(f.lastActivityAt ?? f.lastCallAt),
    counts: { facts: count('facts'), decisions: count('decisions'), openQuestions: count('openQuestions'), files: count('files'), symbols: count('symbols') },
    memories: num(f.memories) ?? 0,
    calls: num(f.calls),
    turns: num(f.turns),
    contextTokens: positive(f.contextTokens),
    notes: f.notes !== false,
    agent: str(f.agent),
    model: str(f.model),
    ...registryFrom(f),
  };
}

export function sessionListFrom(structured: unknown): { total: number; activeToday: number | null; sessions: SessionSummary[] } {
  const f = fields(structured);
  const list = Array.isArray(f.sessions) ? f.sessions : [];
  const sessions = list.map(sessionSummaryFrom).filter((s): s is SessionSummary => s !== null);
  // The server counts over all sessions; older servers do not, then the page is counted.
  return { total: num(f.total) ?? sessions.length, activeToday: num(f.activeToday), sessions };
}

export function sessionDetailFrom(structured: unknown): { session: SessionDetail; memories: Memory[]; calls: SessionCall[]; turns: SessionTurn[]; context: SessionContext | null } | null {
  const f = fields(structured);
  const s = fields(f.session);
  const id = str(s.id);
  if (!id) return null;
  return {
    session: {
      id,
      objective: readableLine(str(s.objective)),
      facts: strings(s.facts),
      files: strings(s.files),
      symbols: strings(s.symbols),
      decisions: strings(s.decisions),
      openQuestions: strings(s.openQuestions ?? s.open_questions),
      updatedAt: toMs(s.updatedAt),
      agent: str(s.agent),
      model: str(s.model),
      parentSessionId: str(s.parentSessionId),
      externalChatId: str(s.externalChatId),
      ...registryFrom(s),
    },
    memories: (Array.isArray(f.memories) ? f.memories : []).map(memoryFrom).filter((m): m is Memory => m !== null),
    calls: (Array.isArray(f.calls) ? f.calls : []).map((c) => {
      const call = fields(c);
      return { tool: str(call.tool), at: toMs(call.at), ok: call.ok !== false, durationMs: num(call.durationMs) };
    }).filter((c) => c.tool),
    turns: (Array.isArray(f.turns) ? f.turns : []).map(sessionTurnFrom).filter((t): t is SessionTurn => t !== null),
    context: sessionContextFrom(f.context),
  };
}

/** The last activity of a session, whichever is known. */
export function lastSeen(session: SessionSummary): number | null {
  return Math.max(session.lastActivityAt ?? 0, session.updatedAt ?? 0) || null;
}

/** "3 min ago" style text for a time in ms. */
export function ago(ms: number | null, now = Date.now()): string {
  if (!ms) return '';
  const s = Math.max(0, Math.round((now - ms) / 1000));
  if (s < 45) return 'just now';
  const m = Math.round(s / 60);
  if (m < 60) return `${m} min ago`;
  const h = Math.round(m / 60);
  if (h < 36) return `${h} h ago`;
  const d = Math.round(h / 24);
  if (d < 60) return `${d} days ago`;
  return new Date(ms).toLocaleDateString(UI_LOCALE);
}

// ---------- Context from ax ----------

export interface ContextTool { tool: string; tokens: number; calls: number }
export interface ContextPart { id: string; label: string; tokens: number; calls: number; tools: ContextTool[] }
/** What ax put into the context of one session. */
export interface SessionContext { totalTokens: number; calls: number; shortenedCalls: number; parts: ContextPart[] }
export interface ContextShare { percent: number; grow: number; minPx: number }

/** A bar segment with tokens is never drawn narrower than this. */
export const CONTEXT_SEGMENT_MIN_PX = 2;

const CONTEXT_PART_IDS: readonly string[] = ['policy', 'code', 'memory', 'session', 'cache', 'specs', 'other'];

/** The color slot of a part: its id when known, else `other`. */
export function contextPartTone(id: string): string {
  return CONTEXT_PART_IDS.includes(id) ? id : 'other';
}

const count = (v: unknown): number => Math.max(0, num(v) ?? 0);

/** The context of a session; null when the server sent none or ax added nothing. */
export function sessionContextFrom(value: unknown): SessionContext | null {
  const f = fields(value);
  const parts: ContextPart[] = [];
  for (const raw of Array.isArray(f.parts) ? f.parts : []) {
    if (!raw || typeof raw !== 'object' || Array.isArray(raw)) continue;
    const part = fields(raw);
    const id = str(part.id);
    const tools = (Array.isArray(part.tools) ? part.tools : [])
      .map((t) => { const tool = fields(t); return { tool: str(tool.tool), tokens: count(tool.tokens), calls: count(tool.calls) }; })
      .filter((t) => t.tool);
    parts.push({ id: id || 'other', label: str(part.label) || id || 'Other', tokens: count(part.tokens), calls: count(part.calls), tools });
  }
  const totalTokens = num(f.totalTokens) ?? parts.reduce((sum, part) => sum + part.tokens, 0);
  if (totalTokens <= 0) return null;
  return { totalTokens, calls: count(f.calls), shortenedCalls: count(f.shortenedCalls), parts };
}

// ---------- Breakdowns (Sessions, Call log, Vault) ----------

export interface BreakdownItem { name: string; tokens: number; count: number }
export interface BreakdownPart { id: string; label: string; tone: string; tokens: number; count: number; items: BreakdownItem[] }
/** Tokens split into parts, the way the Sessions page shows the context from ax. */
export interface Breakdown { totalTokens: number; count: number; parts: BreakdownPart[] }

/** A session's context (whole, or up to one call) as a breakdown: parts by tool group, tools inside. */
export function contextBreakdown(context: SessionContext): Breakdown {
  return {
    totalTokens: context.totalTokens,
    count: context.calls,
    parts: context.parts.map((part) => ({
      id: part.id,
      label: part.label,
      tone: contextPartTone(part.id),
      tokens: part.tokens,
      count: part.calls,
      items: part.tools.map((t) => ({ name: t.tool, tokens: t.tokens, count: t.calls })),
    })),
  };
}

/** The parts of one memory and their color slots, in the order a recall sends them. */
const MEMORY_PARTS: readonly { id: string; label: string; tone: string }[] = [
  { id: 'title', label: 'Title', tone: 'policy' },
  { id: 'body', label: 'Text', tone: 'code' },
  { id: 'tags', label: 'Tags', tone: 'memory' },
  { id: 'files', label: 'Files', tone: 'session' },
];

/**
 * The tokens of one memory by part, from `ax_memory_manage get` (`memory.tokens`); null from an
 * older environment or for an empty memory. Parts without tokens are left out.
 */
export function memoryTokensFrom(structured: unknown): Breakdown | null {
  const tokens = fields(fields(fields(structured).memory).tokens);
  const parts: BreakdownPart[] = MEMORY_PARTS
    .map((part) => ({ ...part, tokens: count(tokens[part.id]), count: 1, items: [] }))
    .filter((part) => part.tokens > 0);
  const totalTokens = parts.reduce((sum, part) => sum + part.tokens, 0);
  if (totalTokens <= 0) return null;
  return { totalTokens, count: 1, parts };
}

/** "999", "12.4K", "1.2M": a token count in at most six characters. */
export function tokenLabel(tokens: number): string {
  const n = Number.isFinite(tokens) ? Math.max(0, Math.round(tokens)) : 0;
  if (n < 1000) return `${n}`;
  if (n < 999_950) return `${(n / 1000).toFixed(1)}K`;
  return `${(n / 1_000_000).toFixed(1)}M`;
}

/**
 * The share of each part in one decimal, summing to exactly 100.0 (largest
 * remainder), with what the bar needs: a flex weight and a minimum width.
 */
export function contextShares(parts: readonly { tokens: number }[]): ContextShare[] {
  const total = parts.reduce((sum, part) => sum + part.tokens, 0);
  if (total <= 0) return parts.map(() => ({ percent: 0, grow: 0, minPx: 0 }));
  const exact = parts.map((part) => (part.tokens / total) * 1000);
  const tenths = exact.map(Math.floor);
  let left = 1000 - tenths.reduce((sum, t) => sum + t, 0);
  const byRemainder = exact.map((e, i) => i).sort((a, b) => (exact[b]! - tenths[b]!) - (exact[a]! - tenths[a]!) || a - b);
  for (const i of byRemainder) {
    if (left <= 0) break;
    tenths[i] = tenths[i]! + 1;
    left -= 1;
  }
  return parts.map((part, i) => ({ percent: tenths[i]! / 10, grow: part.tokens, minPx: part.tokens > 0 ? CONTEXT_SEGMENT_MIN_PX : 0 }));
}

// ---------- Vault: scope, kinds and row text ----------

export type KindTone = 'accent' | 'info' | 'warn' | 'ok' | 'dim';
export interface KindInfo { label: string; icon: string; tone: KindTone }
export interface KindCount { kind: string; count: number }
export type MemoryScope = 'kept' | 'automatic' | 'all';
export interface MemoryFilter {
  text: string;
  kind: string;
  state: 'all' | 'enabled' | 'disabled';
  scope: MemoryScope;
  /** Only the memories stored in this session; absent or empty for all. */
  session?: string;
}
export const DEFAULT_FILTER: MemoryFilter = { text: '', kind: 'all', state: 'all', scope: 'kept' };

const KIND_TABLE: ReadonlyMap<string, KindInfo> = new Map<string, KindInfo>([
  ['decision', { label: 'Decision', icon: 'milestone', tone: 'accent' }],
  ['fix', { label: 'Fix', icon: 'bug', tone: 'info' }],
  ['bug_fix', { label: 'Fix', icon: 'bug', tone: 'info' }],
  ['bug', { label: 'Fix', icon: 'bug', tone: 'info' }],
  ['convention', { label: 'Convention', icon: 'law', tone: 'warn' }],
  ['architecture', { label: 'Architecture', icon: 'symbol-structure', tone: 'accent' }],
  ['lesson', { label: 'Lesson', icon: 'mortar-board', tone: 'ok' }],
  ['policy', { label: 'Policy', icon: 'shield', tone: 'warn' }],
  ['note', { label: 'Note', icon: 'note', tone: 'dim' }],
  ['git', { label: 'Git', icon: 'git-commit', tone: 'dim' }],
  ['turn', { label: 'Turn', icon: 'comment-discussion', tone: 'dim' }],
  ['doc', { label: 'Document', icon: 'book', tone: 'dim' }],
  ['graph_diff', { label: 'Graph change', icon: 'diff', tone: 'dim' }],
  ['activity', { label: 'Activity', icon: 'pulse', tone: 'dim' }],
  ['file_change', { label: 'File change', icon: 'edit', tone: 'dim' }],
]);

/** Records ax writes by itself; the server calls these the recall-only kinds. */
const AUTOMATIC_KINDS: ReadonlySet<string> = new Set(['turn', 'doc', 'graph_diff', 'activity', 'file_change']);
/** Offered in the kind menu when the server sends no counts. */
const FALLBACK_KINDS = ['convention', 'decision', 'fix', 'note'] as const;
const SCOPES: readonly MemoryScope[] = ['kept', 'automatic', 'all'];
const STATES: readonly MemoryFilter['state'][] = ['all', 'enabled', 'disabled'];

/** Label, codicon and tone of a memory kind; an unknown kind gets a readable label. */
export function kindInfo(kind: string): KindInfo {
  const known = KIND_TABLE.get(kind);
  if (known) return { ...known };
  const words = kind.replace(/_+/g, ' ').trim();
  const label = words ? words.charAt(0).toUpperCase() + words.slice(1) : 'Unknown';
  return { label, icon: 'symbol-misc', tone: 'dim' };
}

export function isAutomaticKind(kind: string): boolean {
  return AUTOMATIC_KINDS.has(kind);
}

/** `ax_memory_manage` list: `kinds: [{ kind, count }]`; `null` when the server sends none. */
export function kindCountsFrom(structured: unknown): KindCount[] | null {
  const list = fields(structured).kinds;
  if (!Array.isArray(list)) return null;
  const counts: KindCount[] = [];
  for (const item of list) {
    const f = fields(item);
    const kind = str(f.kind);
    const count = num(f.count);
    if (kind && count !== null && Number.isInteger(count) && count >= 0) counts.push({ kind, count });
  }
  return counts;
}

/** The filter as stored in the browser; a missing or unknown field takes its default. */
export function filterFrom(stored: unknown): MemoryFilter {
  const f = fields(stored);
  return {
    text: typeof f.text === 'string' ? f.text : DEFAULT_FILTER.text,
    kind: str(f.kind) || DEFAULT_FILTER.kind,
    state: STATES.find((s) => s === f.state) ?? DEFAULT_FILTER.state,
    scope: SCOPES.find((s) => s === f.scope) ?? DEFAULT_FILTER.scope,
    ...(typeof f.session === 'string' && f.session ? { session: f.session } : {}),
  };
}

/** 374649 → "374,649", the same in every browser language. */
export function formatCount(n: number): string {
  return n.toLocaleString('en-US');
}

/** Text with every run of whitespace, line breaks included, as one space. */
export function oneLine(text: string): string {
  return text.replace(/\s+/g, ' ').trim();
}

/** The kind to keep after a scope change: a kind that cannot have rows in `scope` becomes `all`. */
export function kindAfterScopeChange(kind: string, scope: MemoryScope): string {
  if (kind === 'all' || scope === 'all') return kind;
  return isAutomaticKind(kind) === (scope === 'automatic') ? kind : 'all';
}

/** Label under the count: `kept` on the untouched default view, else `matching`. */
export function statLabel(filter: MemoryFilter): string {
  const untouched = !filter.text.trim() && filter.kind === DEFAULT_FILTER.kind && filter.state === DEFAULT_FILTER.state && filter.scope === DEFAULT_FILTER.scope;
  return untouched ? 'kept' : 'matching';
}

/** Title of the empty list. `text` is the trimmed filter text. */
export function emptyTitle(scope: MemoryScope, text: string): string {
  if (text) return `No memory mentions “${text}”.`;
  if (scope === 'kept') return 'No kept memories yet.';
  if (scope === 'automatic') return 'No automatic records yet.';
  return 'No memories yet.';
}

/**
 * Options of the kind menu, sorted by kind id. `seen` are the kinds on the first
 * page; `selected` stays in the menu when no row has it any more.
 */
export function kindOptions(counts: KindCount[] | null, seen: readonly string[], selected = 'all'): { kind: string; label: string }[] {
  const all = { kind: 'all', label: 'All kinds' };
  const chosen = selected === 'all' ? [] : [selected];
  if (counts) {
    const listed = counts.some((c) => c.kind === selected) ? counts : [...counts, ...chosen.map((kind) => ({ kind, count: 0 }))];
    const sorted = [...listed].sort((a, b) => a.kind.localeCompare(b.kind));
    return [all, ...sorted.map((c) => ({ kind: c.kind, label: `${kindInfo(c.kind).label} (${formatCount(c.count)})` }))];
  }
  const kinds = [...new Set<string>([...FALLBACK_KINDS, ...seen, ...chosen])].sort((a, b) => a.localeCompare(b));
  return [all, ...kinds.map((kind) => ({ kind, label: kindInfo(kind).label }))];
}
