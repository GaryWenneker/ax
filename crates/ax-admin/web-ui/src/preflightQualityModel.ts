import { UI_LOCALE } from './locale.ts';
// Preflight quality: what `ax_logs` with `quality` returns, read into typed
// rows, and the small pure helpers the page draws with. The scores are
// defined in ax-usage (src/preflight_quality.rs) and on the Remote admin page
// of the docs:
//   relevance = used items / injected items
//   noise     = (unused + duplicate characters) / injected characters
//   missing   = fetches that matched nothing injected / (those + used items)

type Fields = Record<string, unknown>;
const fields = (v: unknown): Fields => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Fields) : {});
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
const int = (v: unknown): number => num(v) ?? 0;
const str = (v: unknown): string | null => (typeof v === 'string' && v.trim() ? v : null);

export interface QualityRow {
  id: number;
  at: number;
  sessionId: string | null;
  agent: string;
  transport: string;
  prompt: string | null;
  tokens: number;
  chars: number;
  durationMs: number | null;
  /** The relevance gate's own figure: share of the reply unrelated to the prompt. */
  gateNoise: number | null;
  /** The items were read from the first 4 KB the log kept, not from a stored manifest. */
  partial: boolean;
  relevance: number | null;
  noise: number | null;
  missingRatio: number | null;
  items: number;
  usedItems: number;
  injectedChars: number;
  noiseChars: number;
  duplicateChars: number;
  missing: number;
  missingTokens: number;
  turnCalls: number;
  /** Later ax calls, a used list or the agent's transcript show what the agent did: the call has scores. */
  observed: boolean;
  /** What the scores rest on: `transcript`, `ax calls` or `none`. */
  evidence: string;
  /** Files the turn read and edited with the agent's own tools (from its transcript). */
  readFiles: number;
  editedFiles: number;
  /** Share of the reply that was always-apply rules and skills (sized, not scored). */
  policyShare: number | null;
}

export function qualityRowFrom(v: unknown): QualityRow | null {
  const f = fields(v);
  const id = num(f.id);
  const at = num(f.at);
  if (id === null || at === null) return null;
  return {
    id,
    at,
    sessionId: str(f.sessionId),
    agent: str(f.agent) ?? 'unknown',
    transport: str(f.transport) ?? 'mcp',
    prompt: str(f.prompt),
    tokens: int(f.tokens),
    chars: int(f.chars),
    durationMs: num(f.durationMs),
    gateNoise: num(f.gateNoise),
    partial: f.partial === true,
    relevance: num(f.relevance),
    noise: num(f.noise),
    missingRatio: num(f.missingRatio),
    items: int(f.items),
    usedItems: int(f.usedItems),
    injectedChars: int(f.injectedChars),
    noiseChars: int(f.noiseChars),
    duplicateChars: int(f.duplicateChars),
    missing: int(f.missing),
    missingTokens: int(f.missingTokens),
    turnCalls: int(f.turnCalls),
    observed: f.observed === true || num(f.relevance) !== null,
    evidence: str(f.evidence) ?? (f.observed === true ? 'ax calls' : 'none'),
    readFiles: int(f.readFiles),
    editedFiles: int(f.editedFiles),
    policyShare: num(f.policyShare),
  };
}

export interface QualityPage { entries: QualityRow[]; total: number; offset: number; since: number }

export function qualityPageFrom(structured: unknown): QualityPage | null {
  const f = fields(structured);
  if (!Array.isArray(f.entries) || num(f.total) === null) return null;
  return {
    entries: f.entries.map(qualityRowFrom).filter((r): r is QualityRow => r !== null),
    total: int(f.total),
    offset: int(f.offset),
    since: int(f.since),
  };
}

export interface Averages {
  calls: number;
  relevance: number | null;
  noise: number | null;
  missing: number | null;
  tokens: number | null;
  durationMs: number | null;
  partialCalls: number;
  /** Calls with scores: the others left no trace of what the agent used. */
  observedCalls: number;
  /** Calls scored from the agent's own transcript of the turn (reads, edits, searches, text). */
  transcriptCalls: number;
  /** Average share of always-apply policy in what was injected. */
  policy: number | null;
}

function averagesFrom(v: unknown): Averages {
  const f = fields(v);
  return { calls: int(f.calls), relevance: num(f.relevance), noise: num(f.noise), missing: num(f.missing), tokens: num(f.tokens), durationMs: num(f.durationMs), partialCalls: int(f.partialCalls), observedCalls: num(f.observedCalls) ?? int(f.calls), transcriptCalls: int(f.transcriptCalls), policy: num(f.policy) };
}

export interface TrendBucket extends Averages { start: number; agent: string }
export interface QualityTrend { overall: Averages; agents: string[]; trend: TrendBucket[]; bucket: 'day' | 'week' }

export function qualityTrendFrom(structured: unknown): QualityTrend | null {
  const f = fields(structured);
  if (!Array.isArray(f.trend)) return null;
  return {
    overall: averagesFrom(f.overall),
    agents: Array.isArray(f.agents) ? f.agents.filter((a): a is string => typeof a === 'string') : [],
    trend: f.trend
      .map((b) => ({ ...averagesFrom(b), start: int(fields(b).start), agent: str(fields(b).agent) ?? 'all' }))
      .sort((a, b) => a.start - b.start || a.agent.localeCompare(b.agent)),
    bucket: f.bucket === 'week' ? 'week' : 'day',
  };
}

export interface ItemVerdict {
  kind: string;
  id: string;
  chars: number;
  scored: boolean;
  used: boolean;
  how: string | null;
  byCall: number | null;
  duplicate: boolean;
  files: string[];
}

export interface MissingFetch { callId: number; tool: string; target: string; tokens: number }
export interface TurnRef { turnId: string; seq: number; prompt: string; memoryId: string | null; startedAt: number; endedAt: number | null }

export interface QualityDetail extends QualityRow {
  injected: ItemVerdict[];
  missingFetches: MissingFetch[];
  turn: TurnRef | null;
  nextPreflight: number | null;
}

export function qualityDetailFrom(structured: unknown): QualityDetail | null {
  const call = fields(fields(structured).call);
  const row = qualityRowFrom(call);
  if (!row) return null;
  const injected = (Array.isArray(call.injected) ? call.injected : []).map((v): ItemVerdict => {
    const f = fields(v);
    return {
      kind: str(f.kind) ?? 'block',
      id: str(f.id) ?? '',
      chars: int(f.chars),
      scored: f.scored !== false,
      used: f.used === true,
      how: str(f.how),
      byCall: num(f.byCall),
      duplicate: f.duplicate === true,
      files: Array.isArray(f.files) ? f.files.filter((x): x is string => typeof x === 'string') : [],
    };
  });
  const missingFetches = (Array.isArray(call.missingFetches) ? call.missingFetches : []).map((v): MissingFetch => {
    const f = fields(v);
    return { callId: int(f.callId), tool: str(f.tool) ?? '', target: str(f.target) ?? '', tokens: int(f.tokens) };
  });
  const t = fields(call.turn);
  const turn = str(t.turnId) ? { turnId: str(t.turnId) as string, seq: int(t.seq), prompt: str(t.prompt) ?? '', memoryId: str(t.memoryId), startedAt: int(t.startedAt), endedAt: num(t.endedAt) } : null;
  return { ...row, injected, missingFetches, turn, nextPreflight: num(call.nextPreflight) };
}

/** "62%", or "–" when there is no figure. */
export function pct(ratio: number | null): string {
  return ratio === null ? '–' : `${Math.round(ratio * 100)}%`;
}

export type Metric = 'relevance' | 'noise' | 'missing';
export const METRICS: readonly Metric[] = ['relevance', 'noise', 'missing'];

export function metricLabel(m: Metric): string {
  return m === 'relevance' ? 'Relevance' : m === 'noise' ? 'Noise' : 'Missing';
}

/** What a metric means, one line, for titles and the legend. */
export function metricHint(m: Metric): string {
  if (m === 'relevance') return 'Share of injected items the agent used in the same turn: read or edited their file, or repeated their terms. Higher is better.';
  if (m === 'noise') return 'Share of injected characters that went unused or were sent twice. Lower is better.';
  return 'Share of the context the agent needed that it had to fetch itself. Lower is better.';
}

/** ok, warn or danger: relevance is good high, noise and missing are good low. */
export function tone(metric: Metric, ratio: number | null): 'ok' | 'warn' | 'danger' | 'none' {
  if (ratio === null) return 'none';
  const good = metric === 'relevance' ? ratio : 1 - ratio;
  return good >= 0.6 ? 'ok' : good >= 0.3 ? 'warn' : 'danger';
}

export function rowMetric(row: QualityRow, m: Metric): number | null {
  return m === 'relevance' ? row.relevance : m === 'noise' ? row.noise : row.missingRatio;
}

export function bucketMetric(b: Averages, m: Metric): number | null {
  return m === 'relevance' ? b.relevance : m === 'noise' ? b.noise : b.missing;
}

export interface Series { name: string; points: { start: number; value: number | null; calls: number; observed: number }[] }

const WEEK_MS = 7 * 86_400_000;

/** The start of the slice `at` falls in, UTC, as ax-usage counts them (weeks start on Monday). */
export function sliceStart(at: number, bucket: 'day' | 'week'): number {
  const DAY = 86_400_000;
  const day = Math.floor(at / DAY) * DAY;
  if (bucket === 'day') return day;
  const weekday = (((Math.floor(at / DAY) + 3) % 7) + 7) % 7;
  return day - weekday * DAY;
}

/** Every slice from `since` to `now`, so a day without calls shows as a gap, not as missing from the axis. */
export function slicesOf(since: number, now: number, bucket: 'day' | 'week'): number[] {
  const step = bucket === 'day' ? 86_400_000 : WEEK_MS;
  const out: number[] = [];
  for (let t = sliceStart(since, bucket); t <= now && out.length < 800; t += step) out.push(t);
  return out;
}

/** Steps the value axis tops out at: round shares, so the four grid lines read as round numbers. */
/** Round steps for the value axis, as shares: the first that fits the values in four steps is used. */
const SCALE_STEPS = [0.0025, 0.005, 0.01, 0.02, 0.025, 0.05, 0.1, 0.2, 0.25] as const;

/**
 * The value axis for `values`: a round step and the ticks from 0 up to the first step above the
 * highest value plus a tenth of headroom, so the line fills the plot whatever its height. All
 * values 0 (or none) give a 1% axis, so a flat line sits at the bottom and is not mistaken for a
 * high one.
 */
export function scaleAxis(values: readonly (number | null)[]): { top: number; ticks: number[] } {
  const max = Math.min(1, Math.max(0, ...values.filter((v): v is number => v !== null)));
  const want = max > 0 ? max * 1.1 : 0.01;
  const step = SCALE_STEPS.find((s) => s * 4 >= want) ?? 0.25;
  const top = Math.min(1, Math.max(step, Math.ceil(want / step - 1e-9) * step));
  const ticks = Array.from({ length: Math.round(top / step) + 1 }, (_, k) => Number((k * step).toFixed(4)));
  return { top: Number(top.toFixed(4)), ticks };
}

/** The top of the value axis for `values` (see `scaleAxis`). */
export function scaleTop(values: readonly (number | null)[]): number {
  return scaleAxis(values).top;
}

/**
 * One sentence on what the trend can and cannot show for `metric`: how many calls have a score,
 * and why the others have none.
 */
export function trendExplanation(overall: Averages, metric: Metric): string {
  const { calls, observedCalls } = overall;
  if (calls === 0) return 'No preflight calls in this period.';
  const share = Math.round((observedCalls / calls) * 100);
  const unscored = calls - observedCalls;
  const fromTranscript = overall.transcriptCalls > 0
    ? ` ${overall.transcriptCalls.toLocaleString(UI_LOCALE)} of them are scored from the agent's own transcript: the files it read and edited, its searches and its text.`
    : '';
  const base = `${observedCalls.toLocaleString(UI_LOCALE)} of ${calls.toLocaleString(UI_LOCALE)} calls (${share}%) have a score.${fromTranscript}`;
  const why = unscored > 0
    ? ` The other ${unscored.toLocaleString(UI_LOCALE)} have no transcript ax can read (another agent, a test run, or a transcript that was cleaned up) and no ax call after preflight; the line skips those days with a dashed bridge.`
    : '';
  const policy = overall.policy !== null && overall.policy > 0
    ? ` Always-apply rules and skills are ${pct(overall.policy)} of what preflight sends; they go with every turn and are not scored.`
    : '';
  const reading = metric === 'relevance'
    ? ' An item counts as used when the turn read or edited its file, named it, or repeated one of its own code terms (a rule about `ModalShell` is used when the agent writes ModalShell). Rule names sent without a body are not rated.'
    : metric === 'missing'
      ? ' Missing counts the files the agent read and the searches it ran that nothing preflight sent covered, plus ax fetches that matched nothing.'
      : '';
  return `${base}${why}${reading}${policy}`;
}

/**
 * One line per agent (or one for all) of one metric, over the same slices:
 * a slice an agent made no calls in has no value, so its line breaks there.
 */
export function seriesOf(trend: readonly TrendBucket[], metric: Metric, slices?: readonly number[]): { starts: number[]; series: Series[] } {
  const starts = [...new Set([...(slices ?? []), ...trend.map((b) => b.start)])].sort((a, b) => a - b);
  const names = [...new Set(trend.map((b) => b.agent))].sort();
  const series = names.map((name) => ({
    name,
    points: starts.map((start) => {
      const b = trend.find((x) => x.start === start && x.agent === name);
      return { start, value: b ? bucketMetric(b, metric) : null, calls: b?.calls ?? 0, observed: b?.observedCalls ?? 0 };
    }),
  }));
  return { starts, series };
}

/**
 * The dashed bridges over gaps: from the last point with a value to the next one,
 * so a line does not stop dead at a day nobody scored.
 */
export function bridgePath(values: readonly (number | null)[], x: (i: number) => number, y: (v: number) => number): string {
  let out = '';
  let last: number | null = null;
  values.forEach((v, i) => {
    if (v === null) return;
    if (last !== null && i - last > 1) out += `M${x(last).toFixed(1)},${y(values[last]!).toFixed(1)} L${x(i).toFixed(1)},${y(v).toFixed(1)} `;
    last = i;
  });
  return out.trim();
}

/** An SVG path through the points that have a value; a gap starts a new piece. */
export function linePath(values: readonly (number | null)[], x: (i: number) => number, y: (v: number) => number): string {
  let out = '';
  let pen = false;
  values.forEach((v, i) => {
    if (v === null) { pen = false; return; }
    out += `${pen ? 'L' : 'M'}${x(i).toFixed(1)},${y(v).toFixed(1)} `;
    pen = true;
  });
  return out.trim();
}

/** The label of an item kind in the blade. */
export function kindLabel(kind: string): string {
  switch (kind) {
    case 'rule': return 'Rule';
    case 'skill': return 'Skill';
    case 'ref': return 'Rule named';
    case 'memory': return 'Memory';
    case 'source': return 'Source';
    case 'ctx': return 'Cached answer';
    case 'meta': return 'Protocol';
    case 'policy': return 'Always-apply policy';
    default: return 'Block';
  }
}

/** Injected items in the order the blade shows them: scored first, unused before used, biggest first. */
export function sortItems(items: readonly ItemVerdict[]): ItemVerdict[] {
  return [...items].sort((a, b) => Number(b.scored) - Number(a.scored) || Number(a.used) - Number(b.used) || b.chars - a.chars);
}

/** The worst calls of a list: lowest relevance, then most missing, then most noise. */
export function worstCalls(rows: readonly QualityRow[], n = 3): QualityRow[] {
  const badness = (r: QualityRow) => (1 - (r.relevance ?? 1)) + (r.missingRatio ?? 0) + (r.noise ?? 0);
  return [...rows].sort((a, b) => badness(b) - badness(a) || b.id - a.id).slice(0, n);
}

/** Period choices of the page, in days. */
export const PERIODS = [7, 30, 90] as const;
export type Period = (typeof PERIODS)[number];
export const DAY_MS = 86_400_000;

/** Per agent: turns with at least one emoji violation, and the violations summed. */
export interface ViolationAgent { agent: string; turns: number; violations: number }
export interface ViolationEntry {
  id: number;
  at: number;
  agent: string;
  sessionId: string | null;
  turnId: string | null;
  /** Emoji counted in the answer. */
  emoji: number;
  violations: number;
  sample: string;
}
export interface EmojiViolations { rule: string; since: number; total: number; agents: ViolationAgent[]; entries: ViolationEntry[] }

function violationEntryFrom(v: unknown): ViolationEntry | null {
  const f = fields(v);
  const id = num(f.id);
  const at = num(f.at);
  if (id === null || at === null) return null;
  return { id, at, agent: str(f.agent) ?? 'unknown', sessionId: str(f.sessionId), turnId: str(f.turnId), emoji: int(f.emoji), violations: int(f.violations), sample: typeof f.sample === 'string' ? f.sample : '' };
}

/**
 * What `ax_logs` with `quality: { violations: 'emoji' }` returns. `null` when
 * the answer is not one (an older Ax, or an error text); agents most violations first.
 */
export function emojiViolationsFrom(structured: unknown): EmojiViolations | null {
  const f = fields(structured);
  if (num(f.total) === null || !Array.isArray(f.agents) || !Array.isArray(f.entries)) return null;
  const agents = f.agents
    .map((a) => { const g = fields(a); const agent = str(g.agent); return agent ? { agent, turns: int(g.turns), violations: int(g.violations) } : null; })
    .filter((a): a is ViolationAgent => a !== null)
    .sort((a, b) => b.violations - a.violations || b.turns - a.turns || a.agent.localeCompare(b.agent));
  const entries = f.entries.map(violationEntryFrom).filter((e): e is ViolationEntry => e !== null).sort((a, b) => b.at - a.at || b.id - a.id);
  return { rule: str(f.rule) ?? 'emoji-moments', since: int(f.since), total: int(f.total), agents, entries };
}
