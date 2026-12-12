// The answer catalogue, generated from ax's tool registry (ax-mcp tool_catalog):
// which tools an answer may call (fact sources, with the actions that only
// read), what each answers, and its argument schema. Every call the answer
// path makes is checked here first; actions and internal tools are refused.

import catalogJson from './generated/answerTools.json' with { type: 'json' };
import type { IntentId } from './askAx.ts';

export type ToolKind = 'fact' | 'action' | 'internal';

interface SchemaProp { type?: string | string[]; enum?: unknown[]; description?: string }
export interface InputSchema { type?: string; properties?: Record<string, SchemaProp>; required?: string[] }

export interface CatalogTool {
  name: string;
  kind: ToolKind;
  answers?: string;
  intents?: IntentId[];
  readActions?: string[];
  cli?: string | null;
  description?: string;
  inputSchema?: InputSchema;
}

export const CATALOG: readonly CatalogTool[] = (catalogJson as { tools: CatalogTool[] }).tools;
export const CATALOG_INTENTS: readonly string[] = (catalogJson as { intents: string[] }).intents;

export function catalogTool(name: string): CatalogTool | null {
  return CATALOG.find((t) => t.name === name) ?? null;
}

/** The fact sources, optionally for one intent. */
export function factTools(intent?: IntentId): CatalogTool[] {
  return CATALOG.filter((t) => t.kind === 'fact' && (!intent || (t.intents ?? []).includes(intent)));
}

const typeOk = (value: unknown, type: string | string[] | undefined): boolean => {
  if (!type) return true;
  const types = Array.isArray(type) ? type : [type];
  return types.some((t) => {
    if (t === 'string') return typeof value === 'string';
    if (t === 'number' || t === 'integer') return typeof value === 'number' && Number.isFinite(value);
    if (t === 'boolean') return typeof value === 'boolean';
    if (t === 'array') return Array.isArray(value);
    if (t === 'object') return typeof value === 'object' && value !== null && !Array.isArray(value);
    return true;
  });
};

/**
 * A call the answer path may make: a fact source, with only arguments its
 * schema knows, of the right type and enum, the required ones present, and an
 * action that only reads. Unknown arguments are dropped; anything else refuses.
 */
export function validateCall(name: string, args: Record<string, unknown>): { ok: true; args: Record<string, unknown> } | { ok: false; error: string } {
  const tool = catalogTool(name);
  if (!tool) return { ok: false, error: `${name} is not a registered tool` };
  if (tool.kind !== 'fact') return { ok: false, error: `${name} is ${tool.kind === 'action' ? 'an action' : 'internal'}: an answer never calls it` };
  const props = tool.inputSchema?.properties ?? {};
  const clean: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(args)) {
    const prop = props[key];
    if (!prop) continue;
    if (!typeOk(value, prop.type)) return { ok: false, error: `${name}: ${key} must be ${String(prop.type)}` };
    if (prop.enum && !prop.enum.includes(value)) return { ok: false, error: `${name}: ${key} must be one of ${prop.enum.join(', ')}` };
    clean[key] = value;
  }
  for (const key of tool.inputSchema?.required ?? []) {
    if (clean[key] === undefined || clean[key] === '') return { ok: false, error: `${name}: ${key} is required` };
  }
  const reads = tool.readActions ?? [];
  // A tool whose actions all write (ax_history's import) reads without one.
  if (reads.length === 0 && clean.action !== undefined && props.action?.enum) {
    return { ok: false, error: `${name}: reads take no action` };
  }
  if (reads.length > 0) {
    const action = clean.action;
    if (typeof action !== 'string' || !reads.includes(action)) return { ok: false, error: `${name}: only ${reads.join(', ')} read` };
  }
  return { ok: true, args: clean };
}

/** The CLI form of a call: the dedicated command's name, and `ax tool` with the exact arguments. */
export function cliFor(name: string, args: Record<string, unknown>): { command: string | null; tool: string } {
  const json = JSON.stringify(args).replace(/'/g, "'\\''");
  return { command: catalogTool(name)?.cli ?? null, tool: `ax tool ${name} --args '${json}'` };
}

/** The fact sources numbered for the model's constrained choice (only those the connection offers). */
export function toolChoices(available?: ReadonlySet<string>): { topic: string; evidence: { n: number; kind: string; date: string; title: string; outcome: string }[]; tools: string[] } {
  const tools = factTools().filter((t) => !available || available.has(t.name));
  return {
    topic: 'ax tools that answer questions',
    evidence: tools.map((t, i) => ({ n: i + 1, kind: 'tool', date: '', title: t.name, outcome: `answers questions about ${t.answers ?? ''}` })),
    tools: tools.map((t) => t.name),
  };
}

/** The tools the model chose: only its citations [n] of the numbered list count. */
export function toolsFromModel(text: string, tools: readonly string[]): string[] {
  const out: string[] = [];
  for (const m of text.matchAll(/\[(\d+(?:\s*,\s*\d+)*)\]/g)) {
    for (const n of m[1]!.split(',')) {
      const name = tools[Number(n.trim()) - 1];
      if (name && !out.includes(name)) out.push(name);
    }
  }
  return out;
}

/**
 * The arguments ax fills in for a tool from the question (the model chooses
 * the tool, never the values): the question for query, prompt and topic, the
 * first code name for symbol and name, the first read action, a limit of 10.
 * Null when a required argument cannot be filled.
 */
export function argsFor(name: string, question: string, symbols: readonly string[]): Record<string, unknown> | null {
  const tool = catalogTool(name);
  if (!tool || tool.kind !== 'fact') return null;
  const props = tool.inputSchema?.properties ?? {};
  const args: Record<string, unknown> = {};
  for (const key of Object.keys(props)) {
    if (key === 'query' || key === 'prompt') args[key] = question;
    else if ((key === 'symbol' || (key === 'name' && (tool.intents ?? []).includes('code'))) && symbols[0]) args[key] = symbols[0];
    else if (key === 'limit' && typeOk(10, props[key]!.type)) args[key] = 10;
    else if (key === 'action' && tool.readActions?.[0]) args[key] = tool.readActions[0];
  }
  const v = validateCall(name, args);
  return v.ok ? v.args : null;
}
