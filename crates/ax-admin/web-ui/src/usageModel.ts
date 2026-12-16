// Budget, session economics and optimisation advice as ax-admin shows them.
// Fields are checked one by one; some numbers only exist in the report text.

type Fields = Record<string, unknown>;
import { UI_LOCALE } from './locale.ts';
import { latestCount, periodStart, type SavingsPeriod } from './logModel.ts';
const fields = (v: unknown): Fields => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Fields) : {});
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
const str = (v: unknown): string => (typeof v === 'string' ? v : '');

export interface Budget {
  decision: string;
  enforced: boolean;
  note: string;
  /** Share of the monthly budget used, from the report text. */
  percentUsed: number | null;
  /** The budget as written in the report, e.g. "€60.00". */
  amount: string;
  /** Stored settings; null from an older server that does not send them. */
  settings: BudgetSettings | null;
  /** Month-to-date numbers in USD; null from an older server. */
  month: BudgetMonth | null;
}

export type BudgetCurrency = 'USD' | 'EUR';
/** How model calls are paid: per token through the API, or a fixed plan. */
export type Billing = 'api' | 'subscription';

/** A subscription plan ax found on this machine (e.g. in ~/.claude.json). */
export interface SubscriptionPlan {
  vendor: string;
  name: string;
  /** Public monthly list price in USD; null when ax does not know it. */
  monthlyUsd: number | null;
  source: string;
}
/** configured: budget.billing set; detected: a plan found on this machine; default: neither. */
export type BillingSource = 'configured' | 'detected' | 'default';

export interface BudgetSettings {
  enabled: boolean;
  monthly: number;
  currency: BudgetCurrency;
  usdPerEur: number | null;
  /** api (default): list prices are spend. subscription: they are an API-equivalent value only. */
  billing: Billing;
  billingSource?: BillingSource;
  plan?: SubscriptionPlan | null;
  workingDays: number;
  /** When the budget was last reset, in Unix milliseconds; null or absent when it was not. */
  resetAt?: number | null;
}

export interface BudgetMonth {
  spentUsd: number;
  projectedUsd: number;
  budgetUsd: number | null;
  remainingUsd: number | null;
  usagePercent: number | null;
  workingDays: number;
  elapsedWorkingDays: number;
  /** Weekend days this month with use; the projection counts them as worked days. */
  weekendDaysUsed: number;
  fxKnown: boolean;
  /** The reset that applies to this month; spend before it is not in `spentUsd`. */
  resetAt: number | null;
  spentBeforeResetUsd: number;
}

function planFrom(v: unknown): SubscriptionPlan | null {
  const p = fields(v);
  const name = str(p.name);
  if (!name) return null;
  return { vendor: str(p.vendor), name, monthlyUsd: num(p.monthlyUsd), source: str(p.source) };
}

const BILLING_SOURCES: readonly BillingSource[] = ['configured', 'detected', 'default'];

function settingsFrom(v: unknown): BudgetSettings | null {
  const s = fields(v);
  if (typeof s.enabled !== 'boolean') return null;
  return {
    enabled: s.enabled,
    monthly: num(s.monthly) ?? 0,
    currency: s.currency === 'EUR' ? 'EUR' : 'USD',
    usdPerEur: num(s.usdPerEur),
    billing: s.billing === 'subscription' ? 'subscription' : 'api',
    billingSource: BILLING_SOURCES.includes(s.billingSource as BillingSource) ? (s.billingSource as BillingSource) : 'configured',
    plan: planFrom(s.plan),
    workingDays: num(s.workingDays) ?? 22,
    resetAt: num(s.resetAt),
  };
}

function monthFrom(v: unknown): BudgetMonth | null {
  const m = fields(v);
  const spent = num(m.spentUsd);
  if (spent === null) return null;
  return {
    spentUsd: spent,
    projectedUsd: num(m.projectedUsd) ?? 0,
    budgetUsd: num(m.budgetUsd),
    remainingUsd: num(m.remainingUsd),
    usagePercent: num(m.usagePercent),
    workingDays: num(m.workingDays) ?? 0,
    elapsedWorkingDays: num(m.elapsedWorkingDays) ?? 0,
    weekendDaysUsed: num(m.weekendDaysUsed) ?? 0,
    fxKnown: m.fxKnown !== false,
    resetAt: num(m.resetAt),
    spentBeforeResetUsd: num(m.spentBeforeResetUsd) ?? 0,
  };
}

/** `ax_budget`: decision fields plus the numbers in its text. */
export function budgetFrom(structured: unknown, text: string): Budget | null {
  const f = fields(structured);
  const decision = str(f.decision);
  if (!decision && !text) return null;
  const pct = /([\d.,]+)\s*%\s*of\s+(?:the\s+)?monthly budget/i.exec(text);
  const amount = /Budget:\s*([^\s].*?)\s*$/im.exec(text);
  const settings = settingsFrom(f.settings);
  const month = monthFrom(f.month);
  const fromText = pct?.[1] ? Number(pct[1].replace(',', '.')) : null;
  return {
    decision: decision || 'unknown',
    enforced: f.enforced === true,
    note: str(f.note),
    // Also on a subscription: the API list-price value is shown against the budget next to the plan.
    percentUsed: fromText ?? (settings?.enabled ? month?.usagePercent ?? null : null),
    amount: amount?.[1]?.trim() || (settings?.enabled && settings.monthly > 0 ? money(settings.monthly, settings.currency) : ''),
    settings,
    month,
  };
}

/** The Edit budget form, as typed. */
export interface BudgetDraft {
  enabled: boolean;
  monthly: string;
  currency: BudgetCurrency;
  usdPerEur: string;
  billing: Billing;
  workingDays: string;
}

export function budgetDraftFrom(settings: BudgetSettings | null): BudgetDraft {
  return {
    enabled: settings?.enabled ?? true,
    monthly: settings && settings.monthly > 0 ? String(settings.monthly) : '',
    currency: settings?.currency ?? 'USD',
    usdPerEur: settings?.usdPerEur ? String(settings.usdPerEur) : '',
    billing: settings?.billing ?? 'api',
    workingDays: String(settings?.workingDays ?? 22),
  };
}

const decimal = (s: string): number => Number(s.trim().replace(',', '.'));

/** What is wrong with the draft, or null when it can be saved. */
export function budgetDraftProblem(d: BudgetDraft): string | null {
  if (!d.enabled) return null;
  const monthly = decimal(d.monthly);
  if (!d.monthly.trim() || !Number.isFinite(monthly) || monthly <= 0) return 'Enter a monthly amount above zero.';
  if (d.currency === 'EUR') {
    const rate = decimal(d.usdPerEur);
    if (!d.usdPerEur.trim() || !Number.isFinite(rate) || rate <= 0) return 'A euro budget needs the dollar rate (USD per 1 EUR), because prices are in USD.';
  }
  const days = Number(d.workingDays.trim());
  if (!Number.isInteger(days) || days < 1 || days > 23) return 'Working days must be a whole number from 1 to 23.';
  return null;
}

/** Arguments for `ax_budget` action=set. Switching off keeps the stored amount. */
export function budgetSetArgs(d: BudgetDraft): Record<string, unknown> {
  if (!d.enabled) return { action: 'set', enabled: false, billing: d.billing };
  const args: Record<string, unknown> = {
    action: 'set',
    enabled: true,
    monthly: decimal(d.monthly),
    currency: d.currency,
    billing: d.billing,
    workingDays: Number(d.workingDays.trim()),
  };
  if (d.currency === 'EUR') args.usdPerEur = decimal(d.usdPerEur);
  return args;
}

export interface Economics {
  sessionId: string;
  turns: number;
  inputTokens: number;
  outputTokens: number;
  cachedTokens: number;
  repeatedOutputTokens: number;
  models: string[];
  currency: string;
  estimatedCost: number | null;
  potentialSaving: number | null;
  largestTool: string;
  toolOutput: { tool: string; tokens: number }[];
}

/** `ax_cost` / `ax_tool_economics`: `{ report: {...} }`. */
export function economicsFrom(structured: unknown): Economics | null {
  const r = fields(fields(structured).report);
  if (Object.keys(r).length === 0) return null;
  const models = Array.isArray(r.models)
    ? r.models.map((m) => (typeof m === 'string' ? m : str(fields(m).model ?? fields(m).name))).filter(Boolean)
    : [];
  const toolOutput = Object.entries(fields(r.tool_output_tokens))
    .map(([tool, tokens]) => ({ tool, tokens: num(tokens) ?? 0 }))
    .sort((a, b) => b.tokens - a.tokens || a.tool.localeCompare(b.tool));
  return {
    sessionId: str(r.session_id),
    turns: num(r.turns) ?? 0,
    inputTokens: num(r.input_tokens) ?? 0,
    outputTokens: num(r.output_tokens) ?? 0,
    cachedTokens: num(r.cached_input_tokens) ?? 0,
    repeatedOutputTokens: num(r.repeated_output_tokens) ?? 0,
    models,
    currency: str(r.currency) || 'EUR',
    estimatedCost: num(r.estimated_model_cost),
    potentialSaving: num(r.potential_optimization_cost),
    largestTool: str(r.largest_tool),
    toolOutput,
  };
}

export interface Advice {
  /** The tool that was called. */
  label: string;
  /** What to use or do instead. */
  alternative: string;
  calls: number;
  tokens: number;
  reductionPercent: number;
  /** `read-guard` or `call-log`; empty from an older server. */
  source: string;
  rule: string;
  /** One sentence that says what to do. */
  advice: string;
  avoidableTokens: number;
  /** False when no size was recorded, so the token figures say nothing. */
  measured: boolean;
}

/** `ax_optimization_advice`: `{ report: { items, total_estimated_avoidable_tokens } }`. */
export function adviceFrom(structured: unknown): { items: Advice[]; avoidableTokens: number } | null {
  const r = fields(fields(structured).report);
  if (!Array.isArray(r.items)) return null;
  const items = r.items
    .map((i): Advice | null => {
      const f = fields(i);
      const label = str(f.label);
      if (!label) return null;
      const tokens = num(f.tokens) ?? 0;
      return {
        label,
        alternative: str(f.alternative),
        calls: num(f.calls) ?? 0,
        tokens,
        reductionPercent: num(f.estimated_reduction_percent) ?? 0,
        source: str(f.source),
        rule: str(f.rule),
        advice: str(f.advice),
        avoidableTokens: num(f.avoidable_tokens) ?? 0,
        measured: typeof f.measured === 'boolean' ? f.measured : tokens > 0,
      };
    })
    .filter((i): i is Advice => i !== null)
    .sort((a, b) => b.avoidableTokens - a.avoidableTokens || b.calls - a.calls || a.label.localeCompare(b.label));
  return { items, avoidableTokens: num(r.total_estimated_avoidable_tokens) ?? 0 };
}

/** "€12.40" in the report's currency. */
export function money(value: number | null, currency: string): string {
  if (value === null) return '–';
  try {
    return new Intl.NumberFormat(UI_LOCALE, { style: 'currency', currency }).format(value);
  } catch {
    return `${value.toFixed(2)} ${currency}`;
  }
}

/** Arguments for `ax_budget` action=reset, or its undo. */
export function budgetResetArgs(undo: boolean): Record<string, unknown> {
  return undo ? { action: 'reset', undo: true } : { action: 'reset' };
}

export type MeterTone = 'ok' | 'warn' | 'danger';

/** What the budget ring shows for a share of the budget. */
export interface MeterReading {
  /** Filled share of the ring, 0 to 100. */
  ring: number;
  value: string;
  label: string;
  tone: MeterTone;
  /** The accessible name. */
  spoken: string;
}

/**
 * The ring fills up to the budget and turns red there. Far above it a
 * percentage says little, so from twice the budget the centre shows the
 * multiple, rounded down: 1204% reads "12x".
 */
export function meterReading(percent: number): MeterReading {
  const ring = Math.min(100, Math.max(0, percent));
  const tone: MeterTone = percent >= 100 ? 'danger' : percent >= 80 ? 'warn' : 'ok';
  const whole = Math.round(percent);
  if (percent < 200) return { ring, value: `${whole}%`, label: 'used', tone, spoken: `${whole} percent used` };
  // Rounded down: tenths under ten times the budget, whole numbers from there.
  const multiple = percent >= 1000 ? Math.floor(percent / 100) : Math.floor(percent / 10) / 10;
  return { ring, value: `${multiple}x`, label: 'the budget', tone, spoken: `${whole} percent used, ${multiple} times the budget` };
}

/** The amount past the budget when `remainingUsd` is negative. */
export function overBudgetUsd(remainingUsd: number | null): number | null {
  return remainingUsd !== null && remainingUsd < 0 ? -remainingUsd : null;
}

export interface MonthUsage {
  from: string;
  to: string;
  events: number;
  pricedEvents: number;
  unpricedEvents: number;
  sessionsMerged: number;
  currency: string;
  cost: number;
  /** A count is null when no event carried it. */
  tokens: { input: number | null; output: number | null; cacheRead: number | null; cacheWrite: number | null };
  totalTokens: number;
  models: { model: string; cost: number; unpricedEvents: number }[];
  agents: { agent: string; cost: number }[];
}

/** `ax_cost` / `ax_tool_economics`: `{ usage: {...} }`, month to date. */
export function monthUsageFrom(structured: unknown): MonthUsage | null {
  const raw = fields(structured).usage;
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const u = fields(raw);
  const t = fields(u.tokens);
  const tokens = { input: num(t.input), output: num(t.output), cacheRead: num(t.cacheRead), cacheWrite: num(t.cacheWrite) };
  const rows = (v: unknown): Fields[] => (Array.isArray(v) ? v.map(fields) : []);
  return {
    from: str(u.from),
    to: str(u.to),
    events: num(u.events) ?? 0,
    pricedEvents: num(u.pricedEvents) ?? 0,
    unpricedEvents: num(u.unpricedEvents) ?? 0,
    sessionsMerged: num(u.sessionsMerged) ?? 0,
    currency: str(u.currency) || 'USD',
    cost: num(u.cost) ?? 0,
    tokens,
    totalTokens: (tokens.input ?? 0) + (tokens.output ?? 0) + (tokens.cacheRead ?? 0) + (tokens.cacheWrite ?? 0),
    models: rows(u.models)
      .filter((m) => str(m.model))
      .map((m) => ({ model: str(m.model), cost: num(m.cost) ?? 0, unpricedEvents: num(m.unpricedEvents) ?? 0 }))
      .sort((a, b) => b.cost - a.cost || a.model.localeCompare(b.model)),
    agents: rows(u.agents)
      .filter((a) => str(a.agent))
      .map((a) => ({ agent: str(a.agent), cost: num(a.cost) ?? 0 }))
      .sort((a, b) => b.cost - a.cost || a.agent.localeCompare(b.agent)),
  };
}

/** Whether the month has any recorded model use: events, imported sessions or cost. */
export function hasMonthUsage(u: MonthUsage | null): boolean {
  return u !== null && (u.events > 0 || u.sessionsMerged > 0 || u.cost > 0);
}

/** Whether a Pi session report has anything to show. */
export function hasSessionUse(e: Economics | null): boolean {
  return e !== null && (e.turns > 0 || e.inputTokens + e.outputTokens > 0);
}

/** One folder of agent transcripts and what the last import found there. */
export interface TranscriptSource {
  /** `claude` or `cursor`. */
  agent: string;
  /** Empty when the server could not tell the folder. */
  dir: string;
  exists: boolean;
  transcripts: number;
  imported: number;
}

export interface ImportStatus {
  state: 'done' | 'running' | 'failed';
  /** When the last import finished, in Unix milliseconds; null before the first one. */
  at: number | null;
  sources: TranscriptSource[];
  error: string;
}

/** Arguments for `ax_cost` that read the agent transcripts now. */
export const IMPORT_NOW_ARGS: Record<string, unknown> = { import: true };

/** `ax_cost`: `{ import: {...} }`. Null from an older server, which does not import. */
export function importFrom(structured: unknown): ImportStatus | null {
  const raw = fields(structured).import;
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const i = fields(raw);
  const state = i.state === 'running' || i.state === 'failed' ? i.state : 'done';
  const sources = (Array.isArray(i.sources) ? i.sources.map(fields) : [])
    .filter((s) => str(s.agent))
    .map((s) => ({
      agent: str(s.agent),
      dir: str(s.dir),
      exists: s.exists === true,
      transcripts: num(s.transcripts) ?? 0,
      imported: num(s.imported) ?? 0,
    }));
  return { state, at: num(i.at), sources, error: str(i.error) };
}

const AGENT_NAMES: Record<string, string> = { claude: 'Claude Code', cursor: 'Cursor', copilot: 'GitHub Copilot CLI' };

/** "Claude Code" for `claude`; an unknown agent keeps its id. */
export function agentName(agent: string): string {
  return AGENT_NAMES[agent] ?? agent;
}

/** What one transcript folder held, in words. */
export function sourceFinding(source: TranscriptSource): string {
  if (!source.dir) return 'the home folder of this machine is unknown';
  if (!source.exists) return 'folder not found';
  if (source.transcripts === 0) return 'no transcripts in it';
  const found = `${source.transcripts.toLocaleString('en-US')} ${source.transcripts === 1 ? 'transcript' : 'transcripts'}`;
  return source.imported > 0 ? `${found}, ${source.imported.toLocaleString('en-US')} new or changed` : `${found}, all read before`;
}

/** What graph answers saved this project this month. */
export interface MonthSavings {
  calls: number;
  graphCalls: number;
  callsWithSavings: number;
  cliCalls: number;
  tokensSaved: number;
  withoutAxTokens: number;
  sentTokens: number;
  costSavedUsd: number;
  referenceModel: string;
  topTools: { tool: string; calls: number }[];
}

/** `ax_cost`: `{ savings: {...} }`. Null from an older server or when the call log could not be read. */
export function monthSavingsFrom(structured: unknown): MonthSavings | null {
  const raw = fields(structured).savings;
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const s = fields(raw);
  return {
    calls: num(s.calls) ?? 0,
    graphCalls: num(s.graphCalls) ?? 0,
    callsWithSavings: num(s.callsWithSavings) ?? 0,
    cliCalls: num(s.cliCalls) ?? 0,
    tokensSaved: num(s.tokensSaved) ?? 0,
    withoutAxTokens: num(s.withoutAxTokens) ?? 0,
    sentTokens: num(s.sentTokens) ?? 0,
    costSavedUsd: num(s.costSavedUsd) ?? 0,
    referenceModel: str(s.referenceModel),
    topTools: (Array.isArray(s.topTools) ? s.topTools.map(fields) : [])
      .filter((t) => str(t.tool))
      .map((t) => ({ tool: str(t.tool), calls: num(t.calls) ?? 0 })),
  };
}

/**
 * Why this month shows no savings, in words; null when there are savings to
 * show. Savings are counted for graph answers only, so a month of
 * `ax_preflight` calls reads 0 and needs saying why.
 */
export function noSavingsReason(savings: MonthSavings | null): string | null {
  if (!savings || savings.tokensSaved > 0) return null;
  if (savings.calls === 0) return 'No call to ax was recorded for this project this month.';
  const calls = `${savings.calls.toLocaleString('en-US')} ${savings.calls === 1 ? 'call' : 'calls'}`;
  if (savings.graphCalls > 0) {
    return `${calls} this month, ${savings.graphCalls.toLocaleString('en-US')} of them graph answers, but none was smaller than the files it replaced.`;
  }
  const tools = savings.topTools.map((t) => `${t.tool} (${t.calls.toLocaleString('en-US')})`).join(', ');
  return `${calls} this month${tools ? `: ${tools}` : ''}. None asked the graph, so nothing was saved.`;
}

/**
 * A USD amount in the budget's currency: catalog prices are USD, and a euro
 * budget converts them with its own `usdPerEur` (amount / rate). Without a
 * euro rate the amount stays in USD, so one card never mixes $ and €.
 */
export function inBudgetCurrency(usd: number, settings: BudgetSettings | null): { value: number; currency: BudgetCurrency } {
  if (settings?.currency === 'EUR' && settings.usdPerEur && settings.usdPerEur > 0) return { value: usd / settings.usdPerEur, currency: 'EUR' };
  return { value: usd, currency: 'USD' };
}

/** `inBudgetCurrency` written as money. */
export function budgetMoney(usd: number | null, settings: BudgetSettings | null): string {
  if (usd === null) return money(null, 'USD');
  const { value, currency } = inBudgetCurrency(usd, settings);
  return money(value, currency);
}

/** One tool's share of the period's savings (server-side `ax_logs` summary). */
export interface SummaryToolSaving { tool: string; calls: number; sent: number; withoutAx: number; saved: number; percent: number }
export interface SummaryToolUse { tool: string; calls: number; errors: number; tokens: number; saved: number }
/** How a slice's saved tokens split; each split adds up to the slice's `saved`. Empty from an older ax. */
export type ChartSplit = 'area' | 'language' | 'tool' | 'kind' | 'agent' | 'transport';
/** Area first: most saving is "files not read", and where those files are is the split that tells most. */
export const CHART_SPLITS: readonly ChartSplit[] = ['area', 'language', 'tool', 'kind', 'agent', 'transport'];
export interface SummaryBucket { start: number; end: number; saved: number; sent: number; calls: number; savedBy: Record<ChartSplit, Record<string, number>> }

/** The Usage page's figures for one period, totalled by ax over every call of it. */
export interface CallSummary {
  calls: number;
  errors: number;
  internalCalls: number;
  from: number | null;
  to: number | null;
  tokens: number;
  saved: number;
  withoutAx: number;
  sent: number;
  countingCalls: number;
  savingCalls: number;
  filesAvoided: number;
  savedPerCall: number;
  medianSaved: number;
  best: { id: number; tool: string; at: number; saved: number; files: number | null } | null;
  perTool: SummaryToolSaving[];
  busiest: SummaryToolUse[];
  timeline: SummaryBucket[];
  /** Breakdowns of the counting calls; each adds up to the totals. Empty from an older ax. */
  byKind: SavingGroup[];
  byTransport: SavingGroup[];
  byAgent: SavingGroup[];
  bySession: SavingGroup[];
  /** By the repo area and the language of the files the answers named. */
  byArea: SavingGroup[];
  byLanguage: SavingGroup[];
  flow: TokenFlow | null;
}

/** One group of a savings breakdown. */
export interface SavingGroup { key: string; label: string; calls: number; sent: number; withoutAx: number; saved: number; percent: number }
/** Tokens by direction: inbound into the agent's context, outbound from the agent. */
export interface TokenFlow { inboundSent: number; inboundWithoutAx: number; outboundRequest: number; outboundKnownCalls: number }

export type Breakdown = 'area' | 'language' | 'kind' | 'flow' | 'tool' | 'agent' | 'session' | 'transport';
export const BREAKDOWNS: readonly Breakdown[] = ['area', 'language', 'tool', 'kind', 'flow', 'agent', 'session', 'transport'];
const BREAKDOWN_LABELS: Record<Breakdown, string> = { area: 'Area', language: 'Language', kind: 'Kind', flow: 'In / out', tool: 'Tool', agent: 'Agent', session: 'Session', transport: 'MCP / CLI' };
export const breakdownLabel = (b: Breakdown): string => BREAKDOWN_LABELS[b];

const GROUP_LABELS: Record<string, string> = {
  files: 'Files not read',
  cache: 'Repeated call, from the chat cache',
  nomatch: 'Lookup found nothing',
  answer: 'Answer that named no files',
  mcp: 'MCP',
  cli: 'CLI',
  unknown: 'Unknown (call without a session)',
  none: 'No session',
  '(no files)': 'No files named',
  '(root)': 'Top folder',
};

/** A readable name for a group key: the server's label, a known key, or the key itself. */
export function groupLabel(key: string, label: string): string {
  return label || GROUP_LABELS[key] || key;
}

function groupsFrom(v: unknown): SavingGroup[] {
  const list = Array.isArray(v) ? v.map(fields) : [];
  return list.filter((g) => str(g.key)).map((g) => {
    const withoutAx = num(g.withoutAx) ?? 0;
    const saved = num(g.saved) ?? 0;
    const key = str(g.key);
    return { key, label: groupLabel(key, str(g.label)), calls: num(g.calls) ?? 0, sent: num(g.sent) ?? 0, withoutAx, saved, percent: withoutAx > 0 ? (saved / withoutAx) * 100 : 0 };
  });
}

function flowFrom(v: unknown): TokenFlow | null {
  const f = fields(v);
  const sent = num(f.inboundSent);
  if (sent === null) return null;
  return { inboundSent: sent, inboundWithoutAx: num(f.inboundWithoutAx) ?? 0, outboundRequest: num(f.outboundRequest) ?? 0, outboundKnownCalls: num(f.outboundKnownCalls) ?? 0 };
}

/** The tool breakdown in the shape of the other breakdowns. */
export function toolGroups(perTool: SummaryToolSaving[]): SavingGroup[] {
  return perTool.map((t) => ({ key: t.tool, label: t.tool, calls: t.calls, sent: t.sent, withoutAx: t.withoutAx, saved: t.saved, percent: t.percent }));
}

function counts(v: unknown): Record<string, number> {
  const out: Record<string, number> = {};
  for (const [k, val] of Object.entries(fields(v))) {
    const x = num(val);
    if (x !== null && x !== 0) out[k] = x;
  }
  return out;
}

export interface ChartSeries { key: string; label: string; total: number }

/**
 * The saved-token series the chart stacks for one split: the biggest `max - 1`
 * keys over all slices, and the rest as "Other". Biggest first.
 */
export function chartSeries(buckets: readonly SummaryBucket[], split: ChartSplit, max = 6): ChartSeries[] {
  const totals = new Map<string, number>();
  for (const b of buckets) for (const [k, v] of Object.entries(b.savedBy[split])) totals.set(k, (totals.get(k) ?? 0) + v);
  const sorted = [...totals.entries()].filter(([, v]) => v > 0).sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
  if (sorted.length === 0) return [];
  const keep = sorted.length <= max ? sorted : sorted.slice(0, max - 1);
  const rest = sorted.slice(keep.length).reduce((sum, [, v]) => sum + v, 0);
  const series = keep.map(([key, total]) => ({ key, label: groupLabel(key, ''), total }));
  return rest > 0 ? [...series, { key: OTHER_SERIES, label: 'Other', total: rest }] : series;
}
export const OTHER_SERIES = '\u0000other';

/**
 * The chart series a breakdown row belongs to, for linking the two on hover: its own key
 * when the chart draws it, else "Other". `null` when the chart is split another way.
 */
export function seriesOfRow(key: string, series: readonly ChartSeries[], sameSplit: boolean): string | null {
  if (!sameSplit || series.length === 0) return null;
  if (series.some((x) => x.key === key && x.key !== OTHER_SERIES)) return key;
  return series.some((x) => x.key === OTHER_SERIES) ? OTHER_SERIES : null;
}

/** A slice's saved tokens per series; the "Other" series takes what the named ones leave. */
export function seriesValues(b: SummaryBucket, split: ChartSplit, series: readonly ChartSeries[]): number[] {
  const by = b.savedBy[split];
  const named = series.filter((x) => x.key !== OTHER_SERIES).map((x) => Math.max(0, by[x.key] ?? 0));
  const known = named.reduce((a, v) => a + v, 0);
  return series.map((x, i) => (x.key === OTHER_SERIES ? Math.max(0, b.saved - known) : named[i] ?? 0));
}

/** `ax_logs` with `summary`: `{ summary: {...} }`; null from an older ax that answers a page instead. */
export function callSummaryFrom(structured: unknown): CallSummary | null {
  const raw = fields(structured).summary;
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const s = fields(raw);
  const rows = (v: unknown): Fields[] => (Array.isArray(v) ? v.map(fields) : []);
  const n = (v: unknown) => num(v) ?? 0;
  const best = s.best && typeof s.best === 'object' ? fields(s.best) : null;
  return {
    calls: n(s.calls),
    errors: n(s.errors),
    internalCalls: n(s.internalCalls),
    from: num(s.from),
    to: num(s.to),
    tokens: n(s.tokens),
    saved: n(s.saved),
    withoutAx: n(s.withoutAx),
    sent: n(s.sent),
    countingCalls: n(s.countingCalls),
    savingCalls: n(s.savingCalls),
    filesAvoided: n(s.filesAvoided),
    savedPerCall: n(s.savedPerCall),
    medianSaved: n(s.medianSaved),
    best: best && str(best.tool) ? { id: n(best.id), tool: str(best.tool), at: n(best.at), saved: n(best.saved), files: num(best.files) } : null,
    perTool: rows(s.perTool).filter((t) => str(t.tool)).map((t) => {
      const withoutAx = n(t.withoutAx);
      const saved = n(t.saved);
      return { tool: str(t.tool), calls: n(t.calls), sent: n(t.sent), withoutAx, saved, percent: withoutAx > 0 ? (saved / withoutAx) * 100 : 0 };
    }),
    busiest: rows(s.busiest).filter((t) => str(t.tool)).map((t) => ({ tool: str(t.tool), calls: n(t.calls), errors: n(t.errors), tokens: n(t.tokens), saved: n(t.saved) })),
    timeline: rows(s.timeline).map((b) => ({
      start: n(b.start), end: n(b.end), saved: n(b.saved), sent: n(b.sent), calls: n(b.calls),
      savedBy: { area: counts(b.savedByArea), language: counts(b.savedByLanguage), kind: counts(b.savedByKind), tool: counts(b.savedByTool), agent: counts(b.savedByAgent), transport: counts(b.savedByTransport) },
    })),
    byKind: groupsFrom(s.byKind),
    byTransport: groupsFrom(s.byTransport),
    byAgent: groupsFrom(s.byAgent),
    bySession: groupsFrom(s.bySession),
    byArea: groupsFrom(s.byArea),
    byLanguage: groupsFrom(s.byLanguage),
    flow: flowFrom(s.flow),
  };
}

/**
 * Which calls a period covers, as `ax_logs` `summary` arguments. Today, this month and this year
 * follow the local calendar; the others count back from now. A custom range runs from the start of
 * its first day to the end of its last (`range`, local `YYYY-MM-DD`). The timeline gets more slices
 * the longer the period, so a year still shows its weeks.
 */
export function summaryArgs(period: SavingsPeriod, now: number, range?: { from: string; to: string }): Record<string, unknown> {
  const n = latestCount(period);
  if (n !== null) return { summary: { latest: n, buckets: n >= 1000 ? 48 : 24 } };
  if (period === 'custom') {
    const from = range ? localDay(range.from) : null;
    const to = range ? localDay(range.to) : null;
    if (from === null || to === null || to < from) return { summary: { since: now - 7 * 24 * 3600_000, buckets: 28 } };
    const until = to + 24 * 3600_000;
    const days = Math.round((until - from) / (24 * 3600_000));
    return { summary: { since: from, until, buckets: Math.min(60, Math.max(12, days)) } };
  }
  const since = periodStart(period, now) ?? 0;
  const buckets = period === 'today' ? 24 : period === 'week' ? 28 : period === 'year' || period === 'this-year' ? 52 : period === 'two-years' || period === 'all' ? 60 : 30;
  return { summary: { since, buckets } };
}

/** Local midnight of `YYYY-MM-DD`, or null when it is not a date. */
export function localDay(text: string): number | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(text);
  if (!m) return null;
  const t = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3])).getTime();
  return Number.isNaN(t) ? null : t;
}

/** `part / whole` as a whole percentage; 0 when there is no whole. */
export function percentOf(part: number, whole: number): number {
  return whole > 0 ? Math.round((part / whole) * 100) : 0;
}

/**
 * What the month's calls would have cost through the API, as a multiple of
 * what the plan costs. Null without a plan price or without spend.
 */
export function apiValueMultiple(spentUsd: number, plan: SubscriptionPlan | null): number | null {
  if (!plan || plan.monthlyUsd === null || plan.monthlyUsd <= 0 || !(spentUsd > 0)) return null;
  const multiple = spentUsd / plan.monthlyUsd;
  // Below a tenth it would read as "0×": too small to say anything.
  return multiple >= 0.1 ? multiple : null;
}

/**
 * USD per input token at the reference model's price, from the month's savings
 * (costSavedUsd is tokensSaved priced at that rate). Null when it cannot be told.
 */
export function inputUsdPerToken(m: MonthSavings | null): number | null {
  if (!m || !(m.tokensSaved > 0) || !(m.costSavedUsd > 0)) return null;
  return m.costSavedUsd / m.tokensSaved;
}

/** One segment of the savings bar: a kind's share of what was saved. */
export interface SavingShare { key: string; label: string; saved: number; percent: number }

/** The kinds that saved something, as shares of the period's saving (most first). */
export function savingShares(groups: SavingGroup[], saved: number): SavingShare[] {
  if (!(saved > 0)) return [];
  return groups.filter((g) => g.saved > 0).map((g) => ({ key: g.key, label: g.label, saved: g.saved, percent: (g.saved / saved) * 100 }));
}
