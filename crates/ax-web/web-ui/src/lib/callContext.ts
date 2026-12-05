/**
 * What one MCP call put into the model's context, read from the sizes its trace
 * lines already carry. Tokens are an estimate: four characters per token.
 */

export const CHARS_PER_TOKEN = 4;

export type ContextPartKey = 'args' | 'inject' | 'text' | 'structured';

export interface ContextPart {
  key: ContextPartKey;
  label: string;
  /** Null when the log line does not carry this size. */
  chars: number | null;
  tokens: number | null;
  /** Percentage of the known total, one decimal. */
  share: number | null;
}

export interface CallContext {
  parts: ContextPart[];
  totalChars: number;
  totalTokens: number;
  /** True when a part exists but its size is unknown, so the total is a lower bound. */
  partial: boolean;
}

type Step = {kind: string; message: string};
type IdStep = Step & {id: string};

const LABELS: Record<ContextPartKey, string> = {
  args: 'Arguments',
  inject: 'Policy inject',
  text: 'Result text',
  structured: 'Structured content',
};
const ORDER: readonly ContextPartKey[] = ['args', 'inject', 'text', 'structured'];

function count(message: string, key: string): number | null {
  const raw = message.match(new RegExp(`\\b${key}=(\\d+)(?=\\s|$)`))?.[1];
  return raw === undefined ? null : Number(raw);
}

/** Size of `args=…`, including the bytes the logger cut off. */
function argsChars(message: string): number | null {
  const start = message.indexOf(' args=');
  if (start < 0) return null;
  const body = message.slice(start + 6).replace(/\s+session=\S+\s*$/, '');
  const cut = body.match(/…\[(\d+) more bytes\]$/);
  return cut ? body.length - cut[0].length + Number(cut[1]) : body.length;
}

function tokensOf(chars: number): number {
  return Math.ceil(chars / CHARS_PER_TOKEN);
}

/** The breakdown for the steps of one call, or null when none of them carries a size. */
export function callContext(steps: readonly Step[]): CallContext | null {
  let args: number | null = null;
  let inject: number | null = null;
  let outText: number | null = null;
  let internalText: number | null = null;
  let structured: number | null = null;
  let structuredUnknown = false;

  for (const step of steps) {
    if (step.kind === 'inbound') {
      args ??= argsChars(step.message);
    } else if (step.kind === 'internal') {
      inject = Math.max(inject ?? 0, count(step.message, 'inject_chars') ?? 0);
      internalText = Math.max(internalText ?? 0, count(step.message, 'text_chars') ?? 0);
    } else if (step.kind === 'outbound' && outText === null) {
      const text = count(step.message, 'text_chars');
      if (text === null) continue;
      outText = text;
      structured = count(step.message, 'structured_chars');
      if (structured === null) {
        if (/\bstructured=true\b/.test(step.message)) structuredUnknown = true;
        else structured = 0;
      }
    }
  }

  // The inject is part of the returned text; before the call returns, the internal sizes stand in.
  const returned = outText ?? Math.max(internalText ?? 0, inject ?? 0);
  const injected = Math.min(inject ?? 0, returned);
  const chars: Record<ContextPartKey, number | null> = {
    args: args ?? 0,
    inject: injected,
    text: returned - injected,
    structured: structuredUnknown ? null : (structured ?? 0),
  };
  const totalChars = ORDER.reduce((sum, key) => sum + (chars[key] ?? 0), 0);
  if (totalChars === 0 && !structuredUnknown) return null;

  const parts = ORDER.map((key): ContextPart => {
    const n = chars[key];
    return {
      key,
      label: LABELS[key],
      chars: n,
      tokens: n === null ? null : tokensOf(n),
      share: n === null ? null : totalChars === 0 ? 0 : Math.round((n / totalChars) * 1000) / 10,
    };
  });
  return {parts, totalChars, totalTokens: tokensOf(totalChars), partial: structuredUnknown};
}

/** `999`, `3.1K`, `1.3M`. */
export function formatTokens(tokens: number): string {
  const short = (value: number, unit: string) => `${Number(value.toFixed(1))}${unit}`;
  if (tokens >= 1_000_000) return short(tokens / 1_000_000, 'M');
  if (tokens >= 1000) return short(tokens / 1000, 'K');
  return String(tokens);
}

export function callTotalLabel(ctx: CallContext): string {
  return `≈ ${formatTokens(ctx.totalTokens)} tokens`;
}

/**
 * Call totals keyed by the id of each call's outbound row, where the total is
 * complete. A call runs from an inbound row up to the next inbound row.
 */
export function callTotalsByEntry(entries: readonly IdStep[]): Map<string, string> {
  const totals = new Map<string, string>();
  let start = 0;
  const close = (end: number) => {
    const steps = entries.slice(start, end);
    const outbound = steps.find((s) => s.kind === 'outbound');
    if (!outbound) return;
    const ctx = callContext(steps);
    if (ctx && ctx.totalChars > 0) totals.set(outbound.id, callTotalLabel(ctx));
  };
  for (let i = 1; i < entries.length; i++) {
    if (entries[i].kind !== 'inbound') continue;
    close(i);
    start = i;
  }
  close(entries.length);
  return totals;
}
