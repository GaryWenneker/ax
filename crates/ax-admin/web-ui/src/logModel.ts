// The MCP call log (`ax_logs`) as ax-admin shows it: entries, totals and a
// breakdown per tool. Server answers are checked field by field.

type Fields = Record<string, unknown>;
const fields = (v: unknown): Fields => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Fields) : {});
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);

export interface LogEntry {
  id: number;
  at: number;
  tool: string;
  transport: string;
  ok: boolean;
  durationMs: number | null;
  responseTokens: number;
  responseChars: number;
  /** Counts toward the savings estimate: a graph answer that replaces file reads. */
  savingsEligible: boolean;
  /** Estimated tokens saved compared with reading the files; null when the server did not say. */
  tokensSaved: number | null;
  /** Files an agent would have read without this answer, and their estimated tokens. */
  counterfactualFiles: number | null;
  counterfactualTokens: number | null;
  counterfactualExactFiles: number | null;
  /** Set when the row came from another machine. */
  replicaOrigin: string;
  /** The session (chat) the call belongs to; null when the environment did not record one. */
  sessionId: string | null;
  /** Made by an ax part itself (ax-admin, an upkeep tool): shown, never counted in a total. */
  internal: boolean;
  /** What the caller sent, secrets masked; null on calls logged before ax kept it. */
  requestPreview: string | null;
  /** The start of what ax answered, secrets masked. */
  responsePreview: string | null;
  /** The user prompt the call carries; null on a call that carries none (a follow-up). */
  prompt: string | null;
  /** The earlier call this follow-up continues. */
  originCallId: number | null;
  /** The prompt of that earlier call. */
  originPrompt: string | null;
  /** Later calls that continue this one, oldest first. */
  followUps: number[];
  /** Share (0..1) of a preflight reply with no relation to the prompt; null when not measured. */
  noiseRatio: number | null;
  /** Characters of the answer the log kept; `responseChars` is what the agent got. */
  responseKeptChars: number | null;
}

export interface LogPage {
  entries: LogEntry[];
  nextBefore: number | null;
  /** Calls that match the filter, when a window was asked for (`offset`); null from an older environment. */
  total: number | null;
  /** Average noise of the preflight calls the filter covers; null when the environment does not measure it. */
  noise: { average: number | null; calls: number } | null;
  /** Bytes of a request or answer the log keeps. */
  previewMaxBytes: number | null;
}

export function logPageFrom(structured: unknown): LogPage | null {
  const f = fields(structured);
  if (!Array.isArray(f.entries)) return null;
  const entries = f.entries
    .map((e): LogEntry | null => {
      const r = fields(e);
      const id = num(r.id);
      const at = num(r.at);
      if (id === null || at === null || typeof r.tool !== 'string') return null;
      return {
        id,
        at: at < 1e12 ? at * 1000 : at,
        tool: r.tool,
        transport: typeof r.transport === 'string' ? r.transport : '',
        ok: r.ok !== false,
        durationMs: num(r.durationMs),
        responseTokens: num(r.responseTokens) ?? 0,
        responseChars: num(r.responseChars) ?? 0,
        savingsEligible: r.savingsEligible === true,
        tokensSaved: num(r.tokensSaved),
        counterfactualFiles: num(r.counterfactualFiles),
        counterfactualTokens: num(r.counterfactualTokens),
        counterfactualExactFiles: num(r.counterfactualExactFiles),
        replicaOrigin: typeof r.replicaOrigin === 'string' ? r.replicaOrigin : '',
        sessionId: typeof r.sessionId === 'string' && r.sessionId ? r.sessionId : null,
        internal: r.internal === true,
        requestPreview: typeof r.requestPreview === 'string' && r.requestPreview ? r.requestPreview : null,
        responsePreview: typeof r.responsePreview === 'string' && r.responsePreview ? r.responsePreview : null,
        prompt: typeof r.prompt === 'string' && r.prompt.trim() ? r.prompt : null,
        originCallId: num(r.originCallId),
        originPrompt: typeof r.originPrompt === 'string' && r.originPrompt.trim() ? r.originPrompt : null,
        followUps: Array.isArray(r.followUps) ? r.followUps.filter((v): v is number => typeof v === 'number' && Number.isFinite(v)) : [],
        noiseRatio: num(r.noiseRatio),
        responseKeptChars: num(r.responseKeptChars),
      };
    })
    .filter((e): e is LogEntry => e !== null);
  const noise = fields(f.noise);
  return {
    entries,
    nextBefore: num(f.nextBefore),
    total: num(f.total),
    noise: f.noise && typeof f.noise === 'object' ? { average: num(noise.average), calls: num(noise.calls) ?? 0 } : null,
    previewMaxBytes: num(f.previewMaxBytes),
  };
}

export interface ToolStat {
  tool: string;
  calls: number;
  errors: number;
  avgMs: number | null;
  tokens: number;
  saved: number;
}

export interface LogStats {
  calls: number;
  errors: number;
  avgMs: number | null;
  p95Ms: number | null;
  tokens: number;
  tools: ToolStat[];
  /** Tokens saved by the calls that count toward savings. */
  saved: number;
  /** What those calls would have cost without the graph (files read directly). */
  withoutAx: number;
  /** Tokens those same calls actually sent. */
  eligibleTokens: number;
  eligibleCalls: number;
  filesAvoided: number;
}

function percentile(sorted: number[], p: number): number | null {
  if (sorted.length === 0) return null;
  const i = Math.min(sorted.length - 1, Math.max(0, Math.ceil((p / 100) * sorted.length) - 1));
  return sorted[i] ?? null;
}

export function logStats(entries: readonly LogEntry[]): LogStats {
  const durations = entries.map((e) => e.durationMs).filter((d): d is number => d !== null).sort((a, b) => a - b);
  const byTool = new Map<string, { calls: number; errors: number; ms: number[]; tokens: number; saved: number }>();
  let saved = 0;
  let withoutAx = 0;
  let eligibleTokens = 0;
  let eligibleCalls = 0;
  let filesAvoided = 0;
  for (const e of entries) {
    if (e.internal) continue;
    const t = byTool.get(e.tool) ?? { calls: 0, errors: 0, ms: [], tokens: 0, saved: 0 };
    t.calls += 1;
    if (!e.ok) t.errors += 1;
    if (e.durationMs !== null) t.ms.push(e.durationMs);
    t.tokens += e.responseTokens;
    const s = savedBy(e);
    t.saved += s;
    if (e.savingsEligible || s > 0) {
      saved += s;
      eligibleCalls += 1;
      eligibleTokens += e.responseTokens;
      withoutAx += e.counterfactualTokens ?? e.responseTokens + s;
      filesAvoided += e.counterfactualFiles ?? 0;
    }
    byTool.set(e.tool, t);
  }
  const tools = [...byTool.entries()]
    .map(([tool, t]) => ({
      tool,
      calls: t.calls,
      errors: t.errors,
      avgMs: t.ms.length ? Math.round(t.ms.reduce((a, b) => a + b, 0) / t.ms.length) : null,
      tokens: t.tokens,
      saved: t.saved,
    }))
    .sort((a, b) => b.calls - a.calls || a.tool.localeCompare(b.tool));
  return {
    calls: entries.length,
    errors: entries.filter((e) => !e.ok).length,
    avgMs: durations.length ? Math.round(durations.reduce((a, b) => a + b, 0) / durations.length) : null,
    p95Ms: percentile(durations, 95),
    // An internal call (ax-admin's own) shows its tokens but is never counted.
    tokens: entries.reduce((sum, e) => sum + (e.internal ? 0 : e.responseTokens), 0),
    tools,
    saved,
    withoutAx,
    eligibleTokens,
    eligibleCalls,
    filesAvoided,
  };
}

/**
 * The calls that arrived since the previous answer for the same list: ids that
 * answer did not hold. `previous` is null when there was no such answer (first
 * load, another filter, another page); nothing has arrived then.
 */
export function arrivedIds(previous: ReadonlySet<number> | null, entries: readonly { id: number }[]): ReadonlySet<number> {
  const arrived = new Set<number>();
  if (previous === null) return arrived;
  for (const e of entries) if (!previous.has(e.id)) arrived.add(e.id);
  return arrived;
}

/** Tokens one call saved: the server's figure, else what reading the files would have cost minus what was sent. */
export function savedBy(e: LogEntry): number {
  if (e.tokensSaved !== null) return Math.max(0, e.tokensSaved);
  if (e.counterfactualTokens !== null) return Math.max(0, e.counterfactualTokens - e.responseTokens);
  return 0;
}

export interface SavingsBucket {
  start: number;
  /** End of the slice (exclusive). */
  end: number;
  saved: number;
  sent: number;
  calls: number;
}

/** Savings per time bucket (oldest first), for a small chart. */
export function savingsOverTime(entries: readonly LogEntry[], buckets = 24): SavingsBucket[] {
  if (entries.length === 0) return [];
  const times = entries.map((e) => e.at);
  const from = Math.min(...times);
  const to = Math.max(...times) + 1;
  const width = Math.max(1, Math.ceil((to - from) / buckets));
  const out: SavingsBucket[] = Array.from({ length: buckets }, (_, i) => ({ start: from + i * width, end: from + (i + 1) * width, saved: 0, sent: 0, calls: 0 }));
  for (const e of entries) {
    const b = out[Math.min(buckets - 1, Math.floor((e.at - from) / width))];
    if (!b) continue;
    b.saved += savedBy(e);
    b.sent += e.responseTokens;
    b.calls += 1;
  }
  return out;
}

/** Which calls the savings card covers. */
export type SavingsPeriod =
  | 'latest-100' | 'latest-500' | 'latest-1000' | 'latest-5000'
  | 'today' | 'week' | 'month' | 'this-month' | 'quarter' | 'year' | 'this-year' | 'two-years' | 'all' | 'custom';

/** The choices shown as buttons; the rest sit in the "More" list next to them. */
export const SAVINGS_PERIODS: readonly SavingsPeriod[] = ['latest-500', 'today', 'week', 'month', 'year', 'all'];
export const MORE_SAVINGS_PERIODS: readonly SavingsPeriod[] = ['latest-100', 'latest-1000', 'latest-5000', 'this-month', 'quarter', 'this-year', 'two-years', 'custom'];
export const ALL_SAVINGS_PERIODS: readonly SavingsPeriod[] = [...SAVINGS_PERIODS, ...MORE_SAVINGS_PERIODS];

/** The number of calls of a "latest" period, or null for a period of time. */
export function latestCount(period: SavingsPeriod): number | null {
  const m = /^latest-(\d+)$/.exec(period);
  return m ? Number(m[1]) : null;
}

const DAY = 24 * 3600_000;

/** Where a period of time starts (Unix ms, local calendar for today, this month and this year); null for a count of calls or a custom range. */
export function periodStart(period: SavingsPeriod, now: number): number | null {
  const d = new Date(now);
  switch (period) {
    case 'today': return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
    case 'week': return now - 7 * DAY;
    case 'month': return now - 30 * DAY;
    case 'this-month': return new Date(d.getFullYear(), d.getMonth(), 1).getTime();
    case 'quarter': return now - 90 * DAY;
    case 'year': return now - 365 * DAY;
    case 'this-year': return new Date(d.getFullYear(), 0, 1).getTime();
    case 'two-years': return now - 730 * DAY;
    case 'all': return 0;
    default: return null;
  }
}

export function periodLabel(period: SavingsPeriod): string {
  const n = latestCount(period);
  if (n !== null) return `Last ${n.toLocaleString('en-US')} calls`;
  switch (period) {
    case 'today': return 'Today';
    case 'week': return '7 days';
    case 'month': return '30 days';
    case 'this-month': return 'This month';
    case 'quarter': return '90 days';
    case 'year': return '12 months';
    case 'this-year': return 'This year';
    case 'two-years': return '2 years';
    case 'all': return 'All time';
    case 'custom': return 'Custom range…';
    default: return period;
  }
}

export interface SavingsWindow {
  entries: LogEntry[];
  /** Oldest and newest call in the window; null when it is empty. */
  from: number | null;
  to: number | null;
  /** True when the loaded log ends before the period starts, so older calls are missing. */
  truncated: boolean;
}

/** The calls in a period, newest first. `loaded` is the page of the log the page holds. */
export function savingsWindow(loaded: readonly LogEntry[], period: SavingsPeriod, now: number, hasMore = false): SavingsWindow {
  const sorted = [...loaded].sort((a, b) => b.at - a.at);
  let entries: LogEntry[];
  let truncated = false;
  const n = latestCount(period);
  if (n !== null) {
    entries = sorted.slice(0, n);
    truncated = sorted.length < n && hasMore;
  } else {
    const start = periodStart(period, now) ?? 0;
    entries = sorted.filter((e) => e.at >= start);
    const oldest = sorted[sorted.length - 1];
    truncated = hasMore && oldest !== undefined && oldest.at > start;
  }
  const last = entries[entries.length - 1];
  return { entries, from: last ? last.at : null, to: entries[0]?.at ?? null, truncated };
}

export interface ToolSaving {
  tool: string;
  calls: number;
  sent: number;
  withoutAx: number;
  saved: number;
  /** Share of the without-ax tokens that was saved, 0 to 100. */
  percent: number;
}

/** Per tool, the calls that count toward savings: sent, without ax, saved. Most saved first. */
export function toolSavings(entries: readonly LogEntry[]): ToolSaving[] {
  const byTool = new Map<string, ToolSaving>();
  for (const e of entries) {
    const s = savedBy(e);
    if (!e.savingsEligible && s <= 0) continue;
    const t = byTool.get(e.tool) ?? { tool: e.tool, calls: 0, sent: 0, withoutAx: 0, saved: 0, percent: 0 };
    t.calls += 1;
    t.sent += e.responseTokens;
    t.saved += s;
    t.withoutAx += e.counterfactualTokens ?? e.responseTokens + s;
    byTool.set(e.tool, t);
  }
  return [...byTool.values()]
    .map((t) => ({ ...t, percent: t.withoutAx > 0 ? (t.saved / t.withoutAx) * 100 : 0 }))
    .sort((a, b) => b.saved - a.saved || a.tool.localeCompare(b.tool));
}

/** The single call that saved the most, or null when none saved anything. */
export function bestSavingCall(entries: readonly LogEntry[]): { entry: LogEntry; saved: number } | null {
  let best: { entry: LogEntry; saved: number } | null = null;
  for (const e of entries) {
    const s = savedBy(e);
    if (s > 0 && (!best || s > best.saved)) best = { entry: e, saved: s };
  }
  return best;
}

/** Running total of saved tokens at the end of each bucket. */
export function cumulativeSaved(buckets: readonly SavingsBucket[]): number[] {
  let sum = 0;
  return buckets.map((b) => (sum += b.saved));
}

/** Round axis steps (1, 2 or 5 times a power of ten) from zero to at least `max`. */
export function axisTicks(max: number, count = 4): number[] {
  if (!(max > 0)) return [0];
  const raw = max / count;
  const power = 10 ** Math.floor(Math.log10(raw));
  const step = ([1, 2, 5, 10].find((m) => m * power >= raw) ?? 10) * power;
  const ticks: number[] = [];
  for (let v = 0; v < max + step; v += step) {
    ticks.push(v);
    if (v >= max) break;
  }
  return ticks;
}

/** "1.2k", "3.4M" for large counts. */
export function compact(n: number): string {
  if (Math.abs(n) >= 1e6) return `${(n / 1e6).toFixed(1).replace(/\.0$/, '')}M`;
  if (Math.abs(n) >= 1e4) return `${Math.round(n / 1e3)}k`;
  if (Math.abs(n) >= 1e3) return `${(n / 1e3).toFixed(1).replace(/\.0$/, '')}k`;
  return String(n);
}

/** "840 ms", "2.3 s". */
export function duration(ms: number | null): string {
  if (ms === null) return '–';
  return ms >= 1000 ? `${(ms / 1000).toFixed(1)} s` : `${ms} ms`;
}
