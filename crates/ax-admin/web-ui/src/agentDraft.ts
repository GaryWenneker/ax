// The structured agent editor's draft (agent-orchestration-overhaul SPEC-08
// U1, U6, U8): one object that the form and the source mode both edit. It is
// the policy agent's frontmatter, unknown keys and their order included, and
// its body. It is saved through `ax_policy_manage`, the one write path.
import { isAlias, parse, parseDocument, stringify, visit } from 'yaml';

/** The frontmatter of a policy agent: every key, in the order written. */
export type Frontmatter = Record<string, unknown>;

export interface Draft {
  frontmatter: Frontmatter;
  body: string;
  /** The stored version this draft starts from; null for a new agent. */
  version: number | null;
}

export type SectionId = 'general' | 'instructions' | 'context' | 'skills' | 'specs' | 'vendor' | 'permissions' | 'execution' | 'scheduling' | 'budget' | 'history' | 'advanced';

export interface Section {
  id: SectionId;
  title: string;
  /** The frontmatter keys this section edits. */
  keys: readonly string[];
  /** Saved as stored fields while the module is off: nothing runs (U1). */
  orchestration: boolean;
}

/** The sections of SPEC-08 U2, in its order. */
export const SECTIONS: readonly Section[] = [
  { id: 'general', title: 'General', keys: ['name', 'displayName', 'description', 'kind', 'parent', 'tags', 'owner', 'enabled'], orchestration: false },
  { id: 'instructions', title: 'Instructions', keys: [], orchestration: false },
  { id: 'context', title: 'Context', keys: ['context', 'memory'], orchestration: false },
  { id: 'skills', title: 'Skills and rules', keys: ['skills', 'rules'], orchestration: false },
  { id: 'specs', title: 'Specifications and plans', keys: ['specs', 'plans'], orchestration: false },
  { id: 'vendor', title: 'Vendor and model', keys: ['vendor', 'model', 'fallbacks', 'vendorOverrides'], orchestration: true },
  { id: 'permissions', title: 'Permissions', keys: ['permissions', 'grants', 'tools', 'disallowedTools'], orchestration: true },
  { id: 'execution', title: 'Execution', keys: ['executionPolicy'], orchestration: true },
  { id: 'scheduling', title: 'Scheduling', keys: [], orchestration: true },
  { id: 'budget', title: 'Budget', keys: ['budget', 'maxTurns'], orchestration: true },
  { id: 'history', title: 'Version history', keys: [], orchestration: false },
  { id: 'advanced', title: 'Advanced', keys: ['listMode'], orchestration: false },
];

/** The list fields `listMode` may name; the server refuses any other. */
export const LIST_MODE_FIELDS = ['fallbacks', 'skills', 'rules', 'specs', 'plans'] as const;

/** Keys the server reads that no section edits: shown in source mode only. */
const READ_ONLY_KEYS = ['status', 'scope', 'extra', 'importedFrom', 'overrides'];

const KNOWN = new Set<string>([...SECTIONS.flatMap((section) => section.keys), ...READ_ONLY_KEYS]);

export function sectionKeys(id: SectionId): readonly string[] {
  return SECTIONS.find((section) => section.id === id)?.keys ?? [];
}

/** The top-level keys neither ax-policy nor the orchestrator reads, in order. They are kept. */
export function unknownKeys(frontmatter: Frontmatter): string[] {
  return Object.keys(frontmatter).filter((key) => !KNOWN.has(key));
}

/** SPEC-08 U6 (Q8-3): a new agent starts restrictive. `defaultMaxCostUsd` is the machine's default cap. */
export function newAgentDraft(name: string, defaultMaxCostUsd?: number | null): Draft {
  const frontmatter: Frontmatter = {
    name,
    description: '',
    enabled: true,
    maxTurns: 20,
    executionPolicy: { requiresApproval: true, timeoutSecs: 1800 },
    permissions: { filesystem: 'read', network: 'none', gitCommit: false, gitPush: false, deploy: false },
    context: { matching: false },
  };
  if (typeof defaultMaxCostUsd === 'number' && Number.isFinite(defaultMaxCostUsd)) frontmatter.budget = { maxCostUsd: defaultMaxCostUsd };
  return { frontmatter, body: '', version: null };
}

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** The value at a dotted path (`permissions.network`). */
export function getPath(frontmatter: Frontmatter, path: string): unknown {
  let value: unknown = frontmatter;
  for (const part of path.split('.')) {
    if (!isObject(value)) return undefined;
    value = value[part];
  }
  return value;
}

/** Nothing to store: an unset field, empty text, an empty list or an empty section. */
function empty(value: unknown): boolean {
  return value === undefined || value === '' || (Array.isArray(value) && value.length === 0) || (isObject(value) && Object.keys(value).length === 0);
}

/**
 * The frontmatter with `path` set; an empty value removes the key, and a
 * section left empty goes too. Other keys keep their place; a new key is
 * added at the end. The input is not changed.
 */
export function setPath(frontmatter: Frontmatter, path: string, value: unknown): Frontmatter {
  const [head = '', ...rest] = path.split('.');
  const next: Frontmatter = { ...frontmatter };
  const inner = rest.length === 0 ? value : setPath(isObject(frontmatter[head]) ? (frontmatter[head] as Frontmatter) : {}, rest.join('.'), value);
  if (empty(inner)) delete next[head];
  else next[head] = inner;
  return next;
}

export type SourceFormat = 'yaml' | 'json';

/** The frontmatter as YAML or JSON text, keys in their order. */
export function toSource(frontmatter: Frontmatter, format: SourceFormat): string {
  if (format === 'json') return `${JSON.stringify(frontmatter, null, 2)}\n`;
  return stringify(frontmatter, { lineWidth: 0, aliasDuplicateObjects: false });
}

export type SourceRead = { ok: true; frontmatter: Frontmatter } | { ok: false; error: string; line: number | null };

function lineAt(text: string, position: number): number {
  return text.slice(0, position).split('\n').length;
}

/**
 * The offset of the first JSON error in `text`, or null when it is valid.
 * The engine's message does not always say where (an unexpected `}` does not).
 */
export function jsonErrorOffset(text: string): number | null {
  let at = 0;
  const space = () => { while (at < text.length && ' \t\r\n'.includes(text.charAt(at))) at++; };
  const fail = (): never => { throw at; };
  const literal = (word: string) => { if (text.startsWith(word, at)) at += word.length; else fail(); };
  const string = () => {
    at++;
    while (at < text.length && text[at] !== '"') {
      if (text[at] === '\n') fail();
      if (text[at] === '\\') {
        at++;
        if (text[at] === 'u') { if (!/^[0-9a-fA-F]{4}$/.test(text.slice(at + 1, at + 5))) fail(); at += 4; }
        else if (!'"\\/bfnrt'.includes(text[at] ?? '')) fail();
      }
      at++;
    }
    if (text[at] !== '"') fail();
    at++;
  };
  const value = (): void => {
    space();
    const c = text[at];
    if (c === '{') {
      at++; space();
      if (text[at] === '}') { at++; return; }
      for (;;) {
        space(); if (text[at] !== '"') fail(); string();
        space(); if (text[at] !== ':') fail(); at++;
        value(); space();
        if (text[at] === ',') { at++; continue; }
        if (text[at] === '}') { at++; return; }
        fail();
      }
    }
    if (c === '[') {
      at++; space();
      if (text[at] === ']') { at++; return; }
      for (;;) {
        value(); space();
        if (text[at] === ',') { at++; continue; }
        if (text[at] === ']') { at++; return; }
        fail();
      }
    }
    if (c === '"') return string();
    if (c === 't') return literal('true');
    if (c === 'f') return literal('false');
    if (c === 'n') return literal('null');
    const number = /^-?(0|[1-9]\d*)(\.\d+)?([eE][+-]?\d+)?/.exec(text.slice(at));
    if (!number) fail();
    at += number![0].length;
  };
  try {
    value(); space();
    return at < text.length ? at : null;
  } catch (offset) {
    return typeof offset === 'number' ? offset : at;
  }
}

/** The first alias in a document that did not resolve, said with its line. */
function aliasError(document: ReturnType<typeof parseDocument>, text: string, error: unknown): SourceRead {
  let alias: { source: string; at: number } | null = null;
  visit(document, (_key, node) => {
    if (isAlias(node)) {
      alias = { source: node.source, at: node.range?.[0] ?? 0 };
      return visit.BREAK;
    }
    return undefined;
  });
  const found = alias as { source: string; at: number } | null;
  if (!found) return { ok: false, error: error instanceof Error ? error.message : String(error), line: null };
  return {
    ok: false,
    error: `*${found.source} is a YAML alias, which is not read here: write the value itself, and quote text that starts with *`,
    line: lineAt(text, found.at),
  };
}

/** Source text read back. An error names the line; the caller keeps its draft. */
export function fromSource(text: string, format: SourceFormat): SourceRead {
  let value: unknown;
  if (format === 'json') {
    try {
      value = JSON.parse(text);
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      const offset = jsonErrorOffset(text);
      return { ok: false, error: message, line: offset === null ? null : lineAt(text, offset) };
    }
  } else {
    const document = parseDocument(text, { prettyErrors: false, uniqueKeys: true });
    const first = document.errors[0];
    if (first) {
      const line = first.linePos?.[0]?.line ?? (typeof first.pos?.[0] === 'number' ? lineAt(text, first.pos[0]) : null);
      return { ok: false, error: first.message, line };
    }
    try {
      value = document.toJS({ maxAliasCount: 0 });
    } catch (error) {
      // An alias (`*name`) throws here; a thrown read would lose the draft (review 08-2).
      return aliasError(document, text, error);
    }
  }
  if (!isObject(value)) return { ok: false, error: 'The frontmatter must be a map of keys to values', line: 1 };
  return { ok: true, frontmatter: value };
}

/** A draft from an `ax_policy_manage` `get` answer; null when the answer is not one. */
export function draftFrom(answer: unknown): Draft | null {
  if (!isObject(answer) || !isObject(answer.item)) return null;
  const { frontmatter, body } = answer.item;
  if (!isObject(frontmatter) || typeof body !== 'string') return null;
  const version = typeof answer.version === 'number' && Number.isInteger(answer.version) ? answer.version : null;
  return { frontmatter: { ...frontmatter }, body, version };
}

/** The `ax_policy_manage` save of a draft: `create` for a new agent, `basedOn` for a stored one. */
export function draftSaveArgs(draft: Draft): Record<string, unknown> {
  const item = { frontmatter: draft.frontmatter, body: draft.body };
  return draft.version === null
    ? { kind: 'agent', action: 'save', create: true, item }
    : { kind: 'agent', action: 'save', basedOn: draft.version, item };
}

/**
 * Review 08-2: the name of a stored agent does not change in this editor. A save
 * is based on the opened agent's version; under another name it would replace
 * that agent or never stop conflicting. Null when Save may go on.
 */
export function renameProblem(opened: string | null, frontmatter: Frontmatter): string | null {
  if (opened === null) return null;
  const name = typeof frontmatter.name === 'string' ? frontmatter.name.trim() : '';
  if (name === opened) return null;
  return `The name of a stored agent cannot change here. Set name back to ${opened}, or use Duplicate to store it under a new name.`;
}

/** Review 08-2: the draft holds changes that are not saved (frontmatter or body; the base version is not one). */
export function draftChanged(draft: Draft | null, loaded: Draft | null): boolean {
  if (!draft || !loaded) return false;
  return draft.body !== loaded.body || JSON.stringify(draft.frontmatter) !== JSON.stringify(loaded.frontmatter);
}

/** Review 08-2 (U6): the machine's default cap, set on a new agent that has none yet. The input is not changed. */
export function withMachineCap(draft: Draft, defaultMaxCostUsd: number | null | undefined): Draft {
  if (typeof defaultMaxCostUsd !== 'number' || !Number.isFinite(defaultMaxCostUsd)) return draft;
  if (getPath(draft.frontmatter, 'budget.maxCostUsd') !== undefined) return draft;
  return { ...draft, frontmatter: setPath(draft.frontmatter, 'budget.maxCostUsd', defaultMaxCostUsd) };
}

/** A list as the form shows it: names separated by commas. Policy writes tools as a list or as text. */
export function listText(value: unknown): string {
  if (Array.isArray(value)) return value.map(String).join(', ');
  return typeof value === 'string' ? value : '';
}

/** Comma-separated names as a list; nothing written clears the field. */
export function listValue(text: string): string[] | undefined {
  const names = text.split(',').map((name) => name.trim()).filter((name) => name.length > 0);
  return names.length > 0 ? names : undefined;
}

/** A number typed in the form; empty clears it. The error is said beside the field and blocks Save. */
export function numberField(text: string, rule: { integer?: boolean; min?: number }): { value: number | undefined; error: string | null } {
  const trimmed = text.trim();
  if (trimmed === '') return { value: undefined, error: null };
  const value = Number(trimmed);
  if (!Number.isFinite(value)) return { value: undefined, error: 'A number' };
  if (rule.integer && !Number.isInteger(value)) return { value: undefined, error: 'A whole number' };
  if (rule.min !== undefined && value < rule.min) return { value: undefined, error: `At least ${rule.min}` };
  return { value, error: null };
}

/** A number field's text that does not read, its problem, and the stored text it was typed over (review 08-3). */
export interface HeldNumber { text: string; error: string; over: string }

/** A stored number as a number field shows it; anything else is empty. */
export function numberText(value: unknown): string {
  return typeof value === 'number' ? String(value) : '';
}

/** The held numbers with `path` held as `entry`, or let go when `entry` is null. */
export function holdNumber(held: Readonly<Record<string, HeldNumber>>, path: string, entry: HeldNumber | null): Record<string, HeldNumber> {
  const next = { ...held };
  if (entry) next[path] = entry; else delete next[path];
  return next;
}

/**
 * The held numbers whose stored value is still the one they were typed over;
 * `held` itself when none was replaced. A value replaced under a field that is
 * not shown ends its problem, so it never blocks Save for ever (review 08-1).
 */
export function heldStill(held: Record<string, HeldNumber>, frontmatter: Frontmatter): Record<string, HeldNumber> {
  const kept = Object.entries(held).filter(([path, entry]) => numberText(getPath(frontmatter, path)) === entry.over);
  return kept.length === Object.keys(held).length ? held : Object.fromEntries(kept);
}

export type NetworkMode = 'inherit' | 'none' | 'allowlist' | 'any';

/** `permissions.network` for the form: none, any, or an allowlist of hosts; unset inherits. */
export function networkForm(value: unknown): { mode: NetworkMode; hosts: string } {
  if (value === 'none' || value === 'any') return { mode: value, hosts: '' };
  if (isObject(value) && Array.isArray(value.allowlist)) return { mode: 'allowlist', hosts: listText(value.allowlist) };
  return { mode: 'inherit', hosts: '' };
}

export function networkValue(form: { mode: NetworkMode; hosts: string }): unknown {
  if (form.mode === 'inherit') return undefined;
  if (form.mode === 'allowlist') return { allowlist: listValue(form.hosts) ?? [] };
  return form.mode;
}

/** Fallbacks as the form shows them: `vendor` or `vendor:model`, comma-separated. */
export function fallbacksText(value: unknown): string {
  if (!Array.isArray(value)) return '';
  return value
    .filter(isObject)
    .map((entry) => (typeof entry.model === 'string' && entry.model !== '' ? `${String(entry.vendor)}:${entry.model}` : String(entry.vendor)))
    .join(', ');
}

export function fallbacksValue(text: string): { vendor: string; model?: string }[] | undefined {
  const entries = listValue(text)?.map((entry) => {
    const at = entry.indexOf(':');
    if (at < 0) return { vendor: entry };
    const vendor = entry.slice(0, at).trim();
    const model = entry.slice(at + 1).trim();
    return model === '' ? { vendor } : { vendor, model };
  });
  return entries && entries.length > 0 ? entries : undefined;
}

// Used by source mode to say which keys a text holds before it is applied.
export { parse as parseYaml };
