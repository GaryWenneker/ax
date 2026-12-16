/**
 * Plan limits according to Claude (ax_cost action=limits): the windows Claude
 * Code sends to `ax statusline` (week, 5h, a per-model week), their history and
 * resets, the same week in ax's own transcript tokens, and the threads by
 * token share. Every figure comes from the server's answer; nothing here
 * estimates a limit or a token total Claude did not report.
 */

type Fields = Record<string, unknown>;
const fields = (v: unknown): Fields => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Fields) : {});
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
const str = (v: unknown): string => (typeof v === 'string' ? v : '');

export const LIMIT_RANGES = ['7d', '30d', '90d'] as const;
export type LimitRange = (typeof LIMIT_RANGES)[number];
/** Short labels: the page's savings period already has a "7 days" choice. */
export const limitRangeLabel = (r: LimitRange): string => r;
const RANGE_WORDS: Record<LimitRange, string> = { '7d': '7 days', '30d': '30 days', '90d': '90 days' };
export const limitRangeWords = (r: LimitRange): string => RANGE_WORDS[r];
export const limitsArgs = (range: LimitRange): Record<string, unknown> => ({ action: 'limits', range });

export interface LimitPoint { at: number; usedPercentage: number }
export interface LimitWindow {
  window: string;
  label: string;
  usedPercentage: number;
  resetsAt: number | null;
  capturedAt: number;
  model: string;
  /** The window reset after this reading; Claude Code has not sent a newer one. */
  resetPassed: boolean;
  /** `claude-api`: ax asked Claude itself; `statusline`: Claude Code's status line sent it. */
  source: 'claude-api' | 'statusline';
  history: LimitPoint[];
  resets: number[];
}
export interface AxWeek {
  calls: number;
  input: number;
  output: number;
  cacheRead: number;
  cacheWrite: number;
  tokens: number;
  tokensWithoutCacheRead: number;
}
export interface Compare {
  from: number;
  to: number;
  /** `claude-week`: the window Claude reported; `last-7-days`: no reading yet. */
  basis: 'claude-week' | 'last-7-days';
  claude: { usedPercentage: number; resetsAt: number | null; capturedAt: number } | null;
  ax: AxWeek;
  statuslineSessions: number;
  sessionsWithoutTranscript: number;
}
export interface Thread {
  sessionId: string;
  title: string | null;
  titleSource: string | null;
  tokens: number;
  calls: number;
  share: number;
  lastAt: number | null;
  project: string;
}
export interface Threads { total: number; count: number; top: Thread[]; otherThreads: number; otherTokens: number }
/** One quota of another vendor's plan, such as Copilot's premium requests. */
export interface VendorQuotaRow {
  quota: string;
  usedPercentage: number | null;
  entitlement: number | null;
  remaining: number | null;
  unlimited: boolean;
  resetsAt: number | null;
}
export interface VendorPlan { vendor: string; plan: string; capturedAt: number; quotas: VendorQuotaRow[] }
export type StatuslineState = 'ax' | 'not-set' | 'other' | 'opted-out' | 'unreadable' | 'unknown';
export interface PlanLimits {
  windows: LimitWindow[];
  snapshots: number;
  compare: Compare | null;
  threads: Threads | null;
  vendors: VendorPlan[];
  statusline: { state: StatuslineState; command: string; chained: string };
}

const AX_WEEK_ZERO: AxWeek = { calls: 0, input: 0, output: 0, cacheRead: 0, cacheWrite: 0, tokens: 0, tokensWithoutCacheRead: 0 };

/** A coding agent that can run on the machine ax serves. */
export type Client = 'claude' | 'copilot' | 'cursor' | 'codex' | 'gemini';

const CLIENT_OF: Record<string, Client> = {
  claude: 'claude', 'claude-code': 'claude', copilot: 'copilot', 'github-copilot': 'copilot', vscode: 'copilot',
  cursor: 'cursor', codex: 'codex', gemini: 'gemini',
};

/**
 * The coding agents seen on this machine: Claude when ax has Claude's plan
 * windows, Claude Code sessions or its status line; a vendor whose plan ax
 * read; and the agent of each session that called ax in the period. A page
 * shows Claude's cards and texts only when Claude is among them, so a machine
 * that runs Copilot gets no Claude texts.
 */
export function clientsInUse(limits: PlanLimits | null, agents: readonly { key: string; calls: number }[]): Set<Client> {
  const out = new Set<Client>();
  if (limits && (limits.windows.length > 0 || (limits.threads?.count ?? 0) > 0 || limits.statusline.state === 'ax')) out.add('claude');
  for (const v of limits?.vendors ?? []) {
    const c = CLIENT_OF[v.vendor.toLowerCase()];
    if (c) out.add(c);
  }
  for (const a of agents) {
    const c = a.calls > 0 ? CLIENT_OF[a.key.toLowerCase()] : undefined;
    if (c) out.add(c);
  }
  return out;
}

/** The answer of ax_cost action=limits, or null when the server has no such action. */
export function planLimitsFrom(structured: unknown): PlanLimits | null {
  const s = fields(structured);
  if (!Array.isArray(s.current)) return null;
  const history = fields(s.history);
  const resets = fields(s.resets);
  const windows: LimitWindow[] = s.current.map(fields).filter((c) => str(c.window) && num(c.usedPercentage) !== null).map((c) => {
    const key = str(c.window);
    const points = Array.isArray(history[key]) ? (history[key] as unknown[]).map(fields) : [];
    return {
      window: key,
      label: str(c.label) || key,
      usedPercentage: num(c.usedPercentage) ?? 0,
      resetsAt: num(c.resetsAt),
      capturedAt: num(c.capturedAt) ?? 0,
      model: str(c.model),
      resetPassed: c.resetPassed === true,
      source: c.source === 'claude-api' ? 'claude-api' : 'statusline',
      history: points.filter((p) => num(p.at) !== null && num(p.usedPercentage) !== null).map((p) => ({ at: num(p.at)!, usedPercentage: num(p.usedPercentage)! })),
      resets: Array.isArray(resets[key]) ? (resets[key] as unknown[]).map(num).filter((v): v is number => v !== null) : [],
    };
  });
  const c = fields(s.compare);
  const a = fields(c.ax);
  const claude = fields(c.claude);
  const compare: Compare | null = num(c.from) === null ? null : {
    from: num(c.from)!,
    to: num(c.to) ?? 0,
    basis: c.basis === 'claude-week' ? 'claude-week' : 'last-7-days',
    claude: num(claude.usedPercentage) === null ? null : { usedPercentage: num(claude.usedPercentage)!, resetsAt: num(claude.resetsAt), capturedAt: num(claude.capturedAt) ?? 0 },
    ax: {
      ...AX_WEEK_ZERO,
      calls: num(a.calls) ?? 0,
      input: num(a.input) ?? 0,
      output: num(a.output) ?? 0,
      cacheRead: num(a.cacheRead) ?? 0,
      cacheWrite: num(a.cacheWrite) ?? 0,
      tokens: num(a.tokens) ?? 0,
      tokensWithoutCacheRead: num(a.tokensWithoutCacheRead) ?? 0,
    },
    statuslineSessions: num(c.statuslineSessions) ?? 0,
    sessionsWithoutTranscript: num(c.sessionsWithoutTranscript) ?? 0,
  };
  const t = fields(s.threads);
  const threads: Threads | null = num(t.total) === null ? null : {
    total: num(t.total) ?? 0,
    count: num(t.count) ?? 0,
    otherThreads: num(t.otherThreads) ?? 0,
    otherTokens: num(t.otherTokens) ?? 0,
    top: (Array.isArray(t.top) ? t.top : []).map(fields).filter((r) => str(r.sessionId)).map((r) => ({
      sessionId: str(r.sessionId),
      title: str(r.title) || null,
      titleSource: str(r.titleSource) || null,
      tokens: num(r.tokens) ?? 0,
      calls: num(r.calls) ?? 0,
      share: num(r.share) ?? 0,
      lastAt: num(r.lastAt),
      project: str(r.project),
    })),
  };
  const sl = fields(s.statusline);
  const state = str(sl.state);
  const vendors: VendorPlan[] = (Array.isArray(s.vendors) ? s.vendors : []).map(fields).filter((v) => str(v.vendor)).map((v) => ({
    vendor: str(v.vendor),
    plan: str(v.plan),
    capturedAt: num(v.capturedAt) ?? 0,
    quotas: (Array.isArray(v.quotas) ? v.quotas : []).map(fields).filter((q) => str(q.quota)).map((q) => ({
      quota: str(q.quota),
      usedPercentage: num(q.usedPercentage),
      entitlement: num(q.entitlement),
      remaining: num(q.remaining),
      unlimited: q.unlimited === true,
      resetsAt: num(q.resetsAt),
    })),
  }));
  return {
    windows,
    vendors,
    snapshots: num(s.snapshots) ?? 0,
    compare,
    threads,
    statusline: {
      state: (['ax', 'not-set', 'other', 'opted-out', 'unreadable'].includes(state) ? state : 'unknown') as StatuslineState,
      command: str(sl.command),
      chained: str(sl.chained),
    },
  };
}

/** A percentage as Claude sent it: whole numbers stay whole. */
export function pctLabel(p: number): string {
  return Math.abs(p - Math.round(p)) < 0.05 ? `${Math.round(p)}%` : `${p.toFixed(1)}%`;
}

/** Tone of a window: under 70% ok, under 90% warn, else danger. */
export function limitTone(p: number): 'ok' | 'warn' | 'danger' {
  return p >= 90 ? 'danger' : p >= 70 ? 'warn' : 'ok';
}

/** Share of ax's tokens in the window that are cache reads, 0..1 (0 without tokens). */
export function cacheReadShare(ax: AxWeek): number {
  return ax.tokens > 0 ? ax.cacheRead / ax.tokens : 0;
}

/**
 * The sparkline of a window's history: SVG points in a `w`×`h` box from
 * `from` to `to` (ms), 0..100% bottom to top, and the x of each reset marker
 * inside the box.
 */
export function sparkline(points: readonly LimitPoint[], resets: readonly number[], from: number, to: number, w: number, h: number): { path: string; markers: number[] } {
  const span = Math.max(1, to - from);
  const x = (at: number) => Math.round(((at - from) / span) * w * 10) / 10;
  const y = (p: number) => Math.round((h - (Math.max(0, Math.min(100, p)) / 100) * h) * 10) / 10;
  const shown = points.filter((p) => p.at >= from && p.at <= to);
  const path = shown.map((p, i) => `${i === 0 ? 'M' : 'L'}${x(p.at)},${y(p.usedPercentage)}`).join(' ');
  return { path, markers: resets.filter((r) => r >= from && r <= to).map(x) };
}

/** The title shown for a thread: its own, else "Untitled session" (the short id is shown beside it). */
export function threadTitle(t: Thread): string {
  return t.title ?? 'Untitled session';
}

const VENDOR_NAMES: Record<string, string> = { copilot: 'GitHub Copilot' };
const QUOTA_NAMES: Record<string, string> = { premium_interactions: 'Premium requests', chat: 'Chat', completions: 'Code completions' };
const PLAN_NAMES: Record<string, string> = { individual: 'Individual', individual_pro: 'Pro+', business: 'Business', enterprise: 'Enterprise', free: 'Free' };

/** "GitHub Copilot", or the vendor's own key. */
export const vendorName = (v: string): string => VENDOR_NAMES[v] ?? v;
/** "Premium requests", or the quota's own key with spaces. */
export const quotaName = (q: string): string => QUOTA_NAMES[q] ?? q.replace(/_/g, ' ');
/** "Pro+", or the plan's own key. */
export const vendorPlanName = (p: string): string => PLAN_NAMES[p] ?? p.replace(/_/g, ' ');
