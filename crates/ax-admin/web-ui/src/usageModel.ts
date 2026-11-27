// Budget, session economics and optimisation advice as ax-admin shows them.
// Fields are checked one by one; some numbers only exist in the report text.

type Fields = Record<string, unknown>;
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

export interface BudgetSettings {
  enabled: boolean;
  monthly: number;
  currency: BudgetCurrency;
  usdPerEur: number | null;
  workingDays: number;
}

export interface BudgetMonth {
  spentUsd: number;
  projectedUsd: number;
  budgetUsd: number | null;
  remainingUsd: number | null;
  usagePercent: number | null;
  workingDays: number;
  elapsedWorkingDays: number;
  fxKnown: boolean;
}

function settingsFrom(v: unknown): BudgetSettings | null {
  const s = fields(v);
  if (typeof s.enabled !== 'boolean') return null;
  return {
    enabled: s.enabled,
    monthly: num(s.monthly) ?? 0,
    currency: s.currency === 'EUR' ? 'EUR' : 'USD',
    usdPerEur: num(s.usdPerEur),
    workingDays: num(s.workingDays) ?? 22,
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
    fxKnown: m.fxKnown !== false,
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
  workingDays: string;
}

export function budgetDraftFrom(settings: BudgetSettings | null): BudgetDraft {
  return {
    enabled: settings?.enabled ?? true,
    monthly: settings && settings.monthly > 0 ? String(settings.monthly) : '',
    currency: settings?.currency ?? 'USD',
    usdPerEur: settings?.usdPerEur ? String(settings.usdPerEur) : '',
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
  if (!d.enabled) return { action: 'set', enabled: false };
  const args: Record<string, unknown> = {
    action: 'set',
    enabled: true,
    monthly: decimal(d.monthly),
    currency: d.currency,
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
  label: string;
  alternative: string;
  calls: number;
  tokens: number;
  reductionPercent: number;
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
      return {
        label,
        alternative: str(f.alternative),
        calls: num(f.calls) ?? 0,
        tokens: num(f.tokens) ?? 0,
        reductionPercent: num(f.estimated_reduction_percent) ?? 0,
      };
    })
    .filter((i): i is Advice => i !== null)
    .sort((a, b) => b.calls - a.calls);
  return { items, avoidableTokens: num(r.total_estimated_avoidable_tokens) ?? 0 };
}

/** "€12.40" in the report's currency. */
export function money(value: number | null, currency: string): string {
  if (value === null) return '–';
  try {
    return new Intl.NumberFormat(undefined, { style: 'currency', currency }).format(value);
  } catch {
    return `${value.toFixed(2)} ${currency}`;
  }
}
