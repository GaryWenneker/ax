// The workflow designer's model (agent-orchestration-overhaul SPEC-10 U1, U2,
// U4): the edits the canvas and its panel make to a workflow definition, and
// the JSON and YAML views of its canonical form. Pure: every edit returns a
// new definition and leaves its input as it was. The definition is what the
// server accepts (crates/ax-orchestrator/src/workflow.rs): `nodes` of kind
// agent, approval or wait with `needs` and one `when` guard, and an optional
// `layout: {nodeId: {x, y}}` the engine ignores (Q10-9).
import { parse, stringify } from 'yaml';

export type WorkflowDoc = Record<string, unknown>;
export type NodeKind = 'agent' | 'approval' | 'wait';
export type SourceFormat = 'json' | 'yaml';

export interface Guard {
  node: string;
  is?: string;
  outcome?: string;
  field?: string;
  op?: string;
  value?: unknown;
}

export interface DesignNode {
  id: string;
  kind: string;
  needs: string[];
  when: Guard | null;
  raw: Record<string, unknown>;
}

export interface DesignEdge {
  from: string;
  to: string;
  /** The `when` of `to` tests `from`. */
  guarded: boolean;
  /** The guard in words, for the canvas: never colour alone. */
  label: string | null;
}

export interface Problem {
  node: string | null;
  edge: { from: string; to: string } | null;
  field: string;
  message: string;
}

export const NODE_KINDS: readonly NodeKind[] = ['agent', 'approval', 'wait'];
export const GUARD_OPS: readonly string[] = ['eq', 'ne', 'lt', 'le', 'gt', 'ge', 'in', 'exists'];
/** The id rule of the server: a letter or digit, then letters, digits, `_` or `-`. */
const ID = /^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$/;

const isRecord = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null && !Array.isArray(value);
const rawNodes = (doc: WorkflowDoc): Record<string, unknown>[] => (Array.isArray(doc.nodes) ? doc.nodes.filter(isRecord) : []);
const strings = (value: unknown): string[] => (Array.isArray(value) ? value.filter((x): x is string => typeof x === 'string') : []);
const layoutOf = (doc: WorkflowDoc): Record<string, unknown> => (isRecord(doc.layout) ? doc.layout : {});

/**
 * A stored guard as the server reads it: a key that holds JSON null is an
 * absent key there (serde `Option` with a default), so it is left out here.
 */
function guardOf(value: unknown): Guard | null {
  if (!isRecord(value) || typeof value.node !== 'string') return null;
  const out: Record<string, unknown> = {};
  for (const [key, held] of Object.entries(value)) if (held !== null) out[key] = held;
  return out as unknown as Guard;
}

/** Present as the server reads a key: neither missing nor JSON null. */
const present = (value: unknown): boolean => value !== undefined && value !== null;

/** The nodes, in the order of the definition. */
export function designNodes(doc: WorkflowDoc): DesignNode[] {
  return rawNodes(doc).map((raw) => ({ id: String(raw.id ?? ''), kind: String(raw.kind ?? ''), needs: strings(raw.needs), when: guardOf(raw.when), raw }));
}

/** The second line of a node on the canvas: its kind and what it runs or waits for. */
export function nodeSummary(node: DesignNode): string {
  if (node.kind === 'agent') return `agent ${typeof node.raw.agent === 'string' && node.raw.agent ? node.raw.agent : '(no agent)'}`;
  if (node.kind === 'wait') return `wait ${typeof node.raw.secs === 'number' ? node.raw.secs : '?'}s`;
  if (node.kind === 'approval') return 'approval';
  return node.kind || '(no kind)';
}

const OP_TEXT: Record<string, string> = { eq: '=', ne: '!=', lt: '<', le: '<=', gt: '>', ge: '>=', in: 'in', exists: 'exists' };

export type GuardMode = 'none' | 'outcome' | 'field';

/**
 * What a guard tests, as it is stored: a `field` key makes a field guard,
 * also while its field is still empty; otherwise it tests an outcome.
 */
export function guardMode(when: Guard | null): GuardMode {
  if (!when) return 'none';
  return present(when.field) ? 'field' : 'outcome';
}

/**
 * The comparison of a field guard as the server reads it (`When::op`): op,
 * else eq with a value, else exists. A null op or value is an absent one.
 */
export function guardOp(when: Guard): string {
  return present(when.op) ? String(when.op) : present(when.value) ? 'eq' : 'exists';
}

/** A guard in words: "if plan completed", "if plan.score >= 3"; a field guard without a field says so. */
export function guardLabel(when: Guard): string {
  if (guardMode(when) === 'field') {
    const op = guardOp(when);
    const subject = `if ${when.node}.${when.field ? String(when.field) : '(no field chosen)'}`;
    const value = present(when.value) ? JSON.stringify(when.value) : '(no value)';
    return op === 'exists' ? `${subject} exists` : `${subject} ${OP_TEXT[op] ?? op} ${value}`;
  }
  return `if ${when.node} ${when.outcome ?? when.is ?? 'completed'}`;
}

/** A typed guard value: JSON when it reads as JSON (3, true, ["a","b"], "3"), else the text itself. */
export function readGuardValue(text: string): unknown {
  try { return JSON.parse(text) as unknown; } catch { return text; }
}

/**
 * Why a typed guard value is not stored, or null: `null` reads as JSON null,
 * which the server reads as no value at all.
 */
export function guardValueProblem(text: string): string | null {
  return readGuardValue(text) === null ? 'null is no value here: type "null" in quotes for the text null, or choose exists to test that the field is there.' : null;
}

/** A stored guard value as it is typed: text as itself, unless it would read as something else; null is no value. */
export function guardValueText(value: unknown): string {
  if (value === undefined || value === null) return '';
  if (typeof value === 'string') return readGuardValue(value) === value ? value : JSON.stringify(value);
  return JSON.stringify(value);
}

/** The fields a node's output schema declares (`output.schema.properties`), in their order. */
export function outputFields(node: DesignNode): string[] {
  const output = node.raw.output;
  const schema = isRecord(output) ? output.schema : undefined;
  const properties = isRecord(schema) ? schema.properties : undefined;
  return isRecord(properties) ? Object.keys(properties) : [];
}

/** The edges: one per need, from the needed node to the node that needs it. */
export function designEdges(doc: WorkflowDoc): DesignEdge[] {
  return designNodes(doc).flatMap((node) => node.needs.map((from) => {
    const guarded = node.when !== null && node.when.node === from;
    return { from, to: node.id, guarded, label: guarded && node.when ? guardLabel(node.when) : null };
  }));
}

const round = (p: { x: number; y: number }) => ({ x: Math.round(p.x), y: Math.round(p.y) });

function mapNodes(doc: WorkflowDoc, change: (raw: Record<string, unknown>) => Record<string, unknown> | null): WorkflowDoc {
  const nodes = rawNodes(doc).map(change).filter((n): n is Record<string, unknown> => n !== null);
  return { ...doc, nodes };
}

/** A node without `needs` and `when` when they are empty, as the server writes it. */
function tidy(raw: Record<string, unknown>): Record<string, unknown> {
  const out = { ...raw };
  if (Array.isArray(out.needs) && out.needs.length === 0) delete out.needs;
  if (out.when === null || out.when === undefined) delete out.when;
  return out;
}

const DEFAULTS: Record<NodeKind, Record<string, unknown>> = {
  agent: { kind: 'agent', agent: '', prompt: '' },
  approval: { kind: 'approval' },
  wait: { kind: 'wait', secs: 60 },
};

/** A new node from the palette: a free id (`agent-1`), its defaults and its place. */
export function addNode(doc: WorkflowDoc, kind: NodeKind, at: { x: number; y: number }): { doc: WorkflowDoc; id: string } {
  const taken = new Set(designNodes(doc).map((n) => n.id));
  let n = 1;
  while (taken.has(`${kind}-${n}`)) n += 1;
  const id = `${kind}-${n}`;
  const nodes = [...rawNodes(doc), { id, ...DEFAULTS[kind] }];
  return { doc: { ...doc, nodes, layout: { ...layoutOf(doc), [id]: round(at) } }, id };
}

/** Stores a node's place in `layout`. */
export function moveNode(doc: WorkflowDoc, id: string, at: { x: number; y: number }): WorkflowDoc {
  return { ...doc, layout: { ...layoutOf(doc), [id]: round(at) } };
}

/** Every given position in `layout`, rounded; places of nodes that are gone are dropped. */
export function withLayout(doc: WorkflowDoc, positions: ReadonlyMap<string, { x: number; y: number }>): WorkflowDoc {
  const ids = new Set(designNodes(doc).map((n) => n.id));
  const layout: Record<string, unknown> = {};
  for (const [id, p] of Object.entries(layoutOf(doc))) if (ids.has(id)) layout[id] = p;
  for (const [id, p] of positions) if (ids.has(id)) layout[id] = round(p);
  return { ...doc, layout };
}

/** The ancestors (what it needs, directly or not) and the dependants of a node. */
export function related(doc: WorkflowDoc, id: string): { ancestors: Set<string>; dependants: Set<string> } {
  const nodes = designNodes(doc);
  const needs = new Map(nodes.map((n) => [n.id, n.needs]));
  const walk = (start: string, next: (at: string) => string[]) => {
    const seen = new Set<string>();
    const todo = [...next(start)];
    while (todo.length > 0) {
      const at = todo.shift()!;
      if (seen.has(at) || at === start) continue;
      seen.add(at);
      todo.push(...next(at));
    }
    return seen;
  };
  return {
    ancestors: walk(id, (at) => needs.get(at) ?? []),
    dependants: walk(id, (at) => nodes.filter((n) => n.needs.includes(at)).map((n) => n.id)),
  };
}

/** `to` needs `from`. Refused: a node needing itself, a need that is there, and a cycle. */
export function connect(doc: WorkflowDoc, from: string, to: string): { doc: WorkflowDoc } | { error: string } {
  if (from === to) return { error: 'A node cannot need itself.' };
  const nodes = designNodes(doc);
  const target = nodes.find((n) => n.id === to);
  if (!target || !nodes.some((n) => n.id === from)) return { error: 'Both nodes must exist.' };
  if (target.needs.includes(from)) return { error: `${to} already needs ${from}.` };
  if (related(doc, from).ancestors.has(to)) return { error: `Not connected: ${from} already waits for ${to}, so ${to} needing ${from} would make a cycle.` };
  return { doc: mapNodes(doc, (raw) => (raw.id === to ? { ...raw, needs: [...strings(raw.needs), from] } : raw)) };
}

/** `to` no longer needs `from`; a guard of `to` on `from` goes with it. */
export function removeEdge(doc: WorkflowDoc, from: string, to: string): WorkflowDoc {
  return mapNodes(doc, (raw) => {
    if (raw.id !== to) return raw;
    const guard = guardOf(raw.when);
    return tidy({ ...raw, needs: strings(raw.needs).filter((n) => n !== from), when: guard && guard.node === from ? null : raw.when });
  });
}

/** Removes a node, its needs on others, guards on it and its place. */
export function removeNode(doc: WorkflowDoc, id: string): WorkflowDoc {
  const next = mapNodes(doc, (raw) => {
    if (raw.id === id) return null;
    const guard = guardOf(raw.when);
    if (!strings(raw.needs).includes(id) && !(guard && guard.node === id)) return raw;
    return tidy({ ...raw, needs: strings(raw.needs).filter((n) => n !== id), when: guard && guard.node === id ? null : raw.when });
  });
  const layout = { ...layoutOf(doc) };
  delete layout[id];
  return { ...next, layout };
}

/**
 * The output mappings of node `id` in a prompt, `{{nodes.<id>.output.<field>}}`
 * (spaces inside the braces allowed, as the server reads them), with `next` as
 * the node: only that exact node, never an id that merely starts with it.
 */
function renameMappings(prompt: string, id: string, next: string): string {
  return prompt.replace(/\{\{(\s*)nodes\.([^.{}\s]+)\.output\.([^.{}\s]+)(\s*)\}\}/g,
    (whole, before: string, node: string, field: string, after: string) => (node === id ? `{{${before}nodes.${next}.output.${field}${after}}}` : whole));
}

/** A new id for a node, followed into needs, guards, output mappings in prompts and layout. */
export function renameNode(doc: WorkflowDoc, id: string, next: string): { doc: WorkflowDoc } | { error: string } {
  if (next === id) return { doc };
  if (!ID.test(next)) return { error: 'An id is a letter or digit, then up to 63 letters, digits, _ or -.' };
  if (designNodes(doc).some((n) => n.id === next)) return { error: `The id ${next} is taken.` };
  const renamed = mapNodes(doc, (raw) => {
    const guard = guardOf(raw.when);
    const out: Record<string, unknown> = { ...raw, id: raw.id === id ? next : raw.id };
    if (Array.isArray(raw.needs)) out.needs = strings(raw.needs).map((n) => (n === id ? next : n));
    if (guard && guard.node === id) out.when = { ...guard, node: next };
    if (typeof raw.prompt === 'string') out.prompt = renameMappings(raw.prompt, id, next);
    return out;
  });
  // A leftover entry under the new id (a node removed by hand from the
  // text) is dropped first, so it cannot move the renamed node.
  const layout: Record<string, unknown> = {};
  for (const [key, p] of Object.entries(layoutOf(doc))) {
    if (key !== next) layout[key === id ? next : key] = p;
  }
  return { doc: isRecord(doc.layout) ? { ...renamed, layout } : renamed };
}

/** Sets one key of a node; `undefined` removes it. */
export function setNodeField(doc: WorkflowDoc, id: string, key: string, value: unknown): WorkflowDoc {
  return mapNodes(doc, (raw) => {
    if (raw.id !== id) return raw;
    const out = { ...raw };
    if (value === undefined) delete out[key];
    else out[key] = value;
    return out;
  });
}

/** Sets or removes (null) the guard of a node. */
export function setGuard(doc: WorkflowDoc, id: string, when: Guard | null): WorkflowDoc {
  return mapNodes(doc, (raw) => (raw.id === id ? tidy({ ...raw, when }) : raw));
}

// Canonical form: a fixed key order, so the JSON and YAML views of one
// workflow are the same form. Comments and the order a text had are not kept.

const TOP_ORDER = ['id', 'name', 'inputs', 'nodes', 'layout'];
const NODE_ORDER = ['id', 'kind', 'agent', 'prompt', 'vendor', 'model', 'timeoutSecs', 'retries', 'maxCostUsd', 'output', 'secs', 'needs', 'when'];
const WHEN_ORDER = ['node', 'is', 'outcome', 'field', 'op', 'value'];
const INPUT_ORDER = ['type', 'required', 'default', 'values'];

function ordered(value: Record<string, unknown>, order: readonly string[]): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const key of order) if (key in value && value[key] !== undefined) out[key] = value[key];
  for (const key of Object.keys(value).filter((k) => !order.includes(k)).sort()) if (value[key] !== undefined) out[key] = value[key];
  return out;
}

/** The canonical form of a definition. */
export function canonical(doc: WorkflowDoc): WorkflowDoc {
  const top = ordered(doc, TOP_ORDER);
  if (Array.isArray(top.nodes)) {
    top.nodes = top.nodes.map((node) => {
      if (!isRecord(node)) return node;
      const out = ordered(node, NODE_ORDER);
      if (isRecord(out.when)) out.when = ordered(out.when, WHEN_ORDER);
      return out;
    });
  }
  if (isRecord(top.inputs)) {
    const inputs: Record<string, unknown> = {};
    for (const key of Object.keys(top.inputs).sort()) {
      const spec = top.inputs[key];
      inputs[key] = isRecord(spec) ? ordered(spec, INPUT_ORDER) : spec;
    }
    top.inputs = inputs;
  }
  if (isRecord(top.layout)) {
    const layout: Record<string, unknown> = {};
    for (const key of Object.keys(top.layout).sort()) {
      const p = top.layout[key];
      layout[key] = isRecord(p) ? ordered(p, ['x', 'y']) : p;
    }
    top.layout = layout;
  }
  return top;
}

/** The canonical form as JSON or YAML text. */
export function toSource(doc: WorkflowDoc, format: SourceFormat): string {
  const form = canonical(doc);
  return format === 'json' ? JSON.stringify(form, null, 2) : stringify(form, { lineWidth: 0 });
}

/** Reads JSON or YAML text into the canonical form; an error names what does not read. */
export function fromSource(text: string, format: SourceFormat): { value: WorkflowDoc | null; error: string | null } {
  if (!text.trim()) return { value: null, error: 'The definition is empty.' };
  let value: unknown;
  try {
    value = format === 'json' ? JSON.parse(text) : parse(text, { uniqueKeys: true, merge: false });
  } catch (e) {
    const said = e instanceof Error ? e.message.split('\n')[0] ?? e.message : '';
    return { value: null, error: `This is not valid ${format === 'json' ? 'JSON' : 'YAML'}: ${said}` };
  }
  if (!isRecord(value)) return { value: null, error: 'A workflow is an object with id, name and nodes.' };
  return { value: canonical(value), error: null };
}

/** The problems of a `workflowValidate` answer, each with its node or edge. */
export function problemsOf(answer: unknown): Problem[] {
  if (!isRecord(answer) || !Array.isArray(answer.problems)) return [];
  return answer.problems.filter(isRecord).map((p) => {
    const edge = isRecord(p.edge) && typeof p.edge.from === 'string' && typeof p.edge.to === 'string' ? { from: p.edge.from, to: p.edge.to } : null;
    return { node: typeof p.node === 'string' ? p.node : null, edge, field: typeof p.field === 'string' ? p.field : '', message: typeof p.message === 'string' ? p.message : String(p.message ?? '') };
  });
}

/** A problem as one line: "node gate, when: bad guard". */
export function problemText(p: Problem): string {
  const where = p.edge ? `edge ${p.edge.from} to ${p.edge.to}` : p.node ? `node ${p.node}` : 'workflow';
  return `${where}${p.field ? `, ${p.field}` : ''}: ${p.message}`;
}

/** A stored workflow as `workflowShow` answers: its definition, version, the keys ax left out and its problems now. */
export interface ShownWorkflow {
  doc: WorkflowDoc;
  version: number | null;
  unknownKeys: Problem[];
  problems: Problem[];
}

/** Reads a `workflowShow` answer; null when it holds no workflow. */
export function shownWorkflow(answer: unknown): ShownWorkflow | null {
  if (!isRecord(answer) || !isRecord(answer.workflow)) return null;
  return {
    doc: canonical(answer.workflow),
    version: typeof answer.version === 'number' ? answer.version : null,
    unknownKeys: problemsOf({ problems: answer.unknownKeys }),
    problems: problemsOf({ problems: answer.problems }),
  };
}

/** Why Save waits: an edit of a stored workflow whose id was changed. Null when the id is the stored one or the workflow is new. */
export function workflowIdProblem(editId: string | null, id: unknown): string | null {
  if (editId === null || id === editId) return null;
  const shown = typeof id === 'string' && id.trim() ? id : '(empty)';
  return `A stored workflow keeps its id: this one is ${editId}, and the source now says ${shown}. `
    + `Change the id back to ${editId} to save, or close and create a new workflow to store it under another id.`;
}

/** The `workflowSave` arguments: a new workflow is created; an edit is based on its stored version and names its id. */
export function workflowSaveArgs(body: WorkflowDoc, editId: string | null, basedOn: number | null): Record<string, unknown> {
  return editId === null || basedOn === null ? { action: 'workflowSave', body, create: true } : { action: 'workflowSave', body, basedOn, id: editId };
}
