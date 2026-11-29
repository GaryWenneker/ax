import {
  formatInstantInZone,
  resolveTimeZone,
} from './timeZone.ts';
import { traceIdsFromMessage } from './traceIds.ts';

/** Unicode axe (U+1FA93) — prefix for ax logging and chat output. */
export const AX_LOG_ICON = '🪓';

/** Ensure user-visible ax text includes the axe icon once. */
export function withAxLogIcon(message: string): string {
  const trimmed = message.trimStart();
  if (trimmed.includes(`[ax] ${AX_LOG_ICON}`) || trimmed.startsWith(AX_LOG_ICON)) {
    return trimmed;
  }
  if (trimmed.startsWith('[ax]')) {
    return trimmed.replace('[ax]', `[ax] ${AX_LOG_ICON}`);
  }
  if (trimmed.startsWith('[ax-mcp]')) {
    return trimmed.replace('[ax-mcp]', `[ax-mcp] ${AX_LOG_ICON}`);
  }
  return `${AX_LOG_ICON} ${trimmed}`;
}

export const MCP_TRACE_EVENTS_URL = '/api/usage/mcp-trace/events';
export const MCP_TRACE_PATH_URL = '/api/usage/mcp-trace/path';
export const MCP_TRACE_CHUNK_URL = '/api/usage/mcp-trace/chunk';

export type TraceKind =
  | 'inbound'
  | 'enrich'
  | 'internal'
  | 'outbound'
  | 'preview'
  | 'error'
  | 'plugin'
  | 'lsp'
  | 'ship'
  | 'share'
  | 'workspace'
  | 'embed'
  | 'action'
  | 'memory'
  | 'policy'
  | 'cli'
  | 'hook'
  | 'agent'
  | 'other';

/** The short badge for each kind, as the filter chips show it. */
const TRACE_KIND_BADGES: Record<TraceKind, string> = {
  inbound: 'IN',
  enrich: 'ENR',
  internal: 'INT',
  outbound: 'OUT',
  preview: 'PREV',
  error: 'ERR',
  plugin: 'PLG',
  lsp: 'LSP',
  ship: 'SHIP',
  share: 'SHR',
  workspace: 'WS',
  embed: 'EMB',
  action: 'ACT',
  memory: 'MEM',
  policy: 'POL',
  cli: 'CLI',
  hook: 'HOOK',
  agent: 'AGT',
  other: 'LOG',
};

export function traceKindBadge(kind: TraceKind): string {
  return TRACE_KIND_BADGES[kind];
}

/** The label for each kind, as the filter chips and the inspector show it. */
const TRACE_KIND_LABELS: Record<TraceKind, string> = {
  inbound: 'Inbound',
  outbound: 'Outbound',
  preview: 'Preview',
  error: 'Error',
  internal: 'Internal',
  enrich: 'Enrich',
  plugin: 'Plugin',
  lsp: 'LSP',
  ship: 'Ship',
  share: 'Share',
  workspace: 'Workspace',
  embed: 'Embed',
  action: 'Action',
  memory: 'Memory',
  policy: 'Policy',
  cli: 'CLI',
  hook: 'Hook',
  agent: 'Agent',
  other: 'Other',
};

export function traceKindLabel(kind: TraceKind): string {
  return TRACE_KIND_LABELS[kind];
}

export interface TraceFilterOptions {
  kindCounts: Record<TraceKind, number>;
  dateOptions: string[];
  toolOptions: string[];
  textPayloadCount: number;
}

/** What the Logging filter sheet offers for the loaded entries: counts per kind, days (newest first), tools. */
export function traceFilterOptions(entries: TraceEntry[]): TraceFilterOptions {
  const kindCounts = Object.fromEntries(
    (Object.keys(TRACE_KIND_LABELS) as TraceKind[]).map((kind) => [kind, 0]),
  ) as Record<TraceKind, number>;
  const days = new Set<string>();
  const tools = new Set<string>();
  let textPayloadCount = 0;
  for (const e of entries) {
    kindCounts[e.kind] += 1;
    if (e.day) days.add(e.day);
    if (e.tool) tools.add(e.tool);
    if (entryHasTextPayload(e)) textPayloadCount += 1;
  }
  return {
    kindCounts,
    dateOptions: [...days].sort((a, b) => b.localeCompare(a)),
    toolOptions: [...tools].sort((a, b) => a.localeCompare(b)),
    textPayloadCount,
  };
}

/** Human-readable text option keys (and leaf path segments) to promote in Logging. */
export const TEXT_PAYLOAD_KEYS = ['prompt', 'query', 'text', 'message', 'q'] as const;
export type TextPayloadKey = (typeof TEXT_PAYLOAD_KEYS)[number];

export type TextPayload = { key: string; leaf: TextPayloadKey; value: string };

const TEXT_KEY_SET = new Set<string>(TEXT_PAYLOAD_KEYS);

const TEXT_KEY_PRIORITY: TextPayloadKey[] = ['prompt', 'query', 'text', 'message', 'q'];

function leafKeyName(path: string): string {
  const seg = path.includes('.') ? path.slice(path.lastIndexOf('.') + 1) : path;
  const bare = seg.replace(/\[\d+]$/, '');
  return bare.toLowerCase();
}

function isTextLeafKey(path: string): boolean {
  return TEXT_KEY_SET.has(leafKeyName(path));
}

function asTextLeaf(path: string): TextPayloadKey {
  return leafKeyName(path) as TextPayloadKey;
}

export interface TraceEntry {
  id: string;
  raw: string;
  /** Display timestamp with date in the active timezone. */
  time: string;
  /** Calendar day `YYYY-MM-DD` (in active timezone) for date filtering. */
  day: string | null;
  /** UTC epoch ms for the log line; null when the line had no parseable time. */
  instantMs: number | null;
  kind: TraceKind;
  /** Short kind badge label. */
  badge: string;
  /** Main message without timestamp / [ax-mcp] prefix. */
  message: string;
  /** Optional tool name for highlighting. */
  tool: string | null;
  origin?: string;
  /** Session id from `session=` on the log line, when present. */
  sessionId?: string | null;
  /** Turn id from `turn=` on the log line, when present. */
  turnId?: string | null;
}

/** Active IANA zone for Logging Date/time (resolved; never empty). */
let activeTimeZone = resolveTimeZone('');

/** Apply Settings → Interface → Timezone (empty/local = browser). */
export function setTraceTimeZone(configured?: string | null): string {
  activeTimeZone = resolveTimeZone(configured);
  return activeTimeZone;
}

export function getTraceTimeZone(): string {
  return activeTimeZone;
}

/** Recompute `time` / `day` for an entry after the timezone setting changes. */
export function reformatTraceEntry(
  entry: TraceEntry,
  timeZone?: string,
): TraceEntry {
  if (entry.instantMs == null) return entry;
  const { time, day } = formatInstantInZone(
    entry.instantMs,
    timeZone ?? activeTimeZone,
  );
  return { ...entry, time, day: day || null };
}

export type TraceMsgPart =
  | { type: 'text'; text: string }
  | { type: 'key'; text: string }
  | { type: 'val'; text: string }
  | { type: 'tool'; text: string };

/** Split a message into colored key / value / tool segments for the UI. */
export function colorizeTraceMessage(message: string, tool: string | null): TraceMsgPart[] {
  const parts: TraceMsgPart[] = [];
  const re = /(\b[A-Za-z_][\w-]*=)|(\bax_[A-Za-z0-9_]+)|("(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|[\[\]{}(),:]|\S+)/g;
  let m: RegExpExecArray | null;
  let last = 0;
  while ((m = re.exec(message)) !== null) {
    if (m.index > last) {
      parts.push({ type: 'text', text: message.slice(last, m.index) });
    }
    const token = m[0];
    if (m[1]) {
      parts.push({ type: 'key', text: token });
    } else if (m[2] || (tool && token === tool)) {
      parts.push({ type: 'tool', text: token });
    } else if (/^[=:]/.test(token) || token === '[' || token === ']' || token === '{' || token === '}' || token === ',' || token === '(' || token === ')') {
      parts.push({ type: 'text', text: token });
    } else {
      parts.push({ type: 'val', text: token });
    }
    last = m.index + token.length;
  }
  if (last < message.length) {
    parts.push({ type: 'text', text: message.slice(last) });
  }
  return parts.length ? parts : [{ type: 'text', text: message }];
}

function extractTool(body: string): string | null {
  const explicit = body.match(/\btool=([A-Za-z0-9_:-]+)/);
  if (explicit?.[1]) return explicit[1];

  const cliCmd = body.match(/\bcli\s+cmd=([A-Za-z0-9_-]+)/);
  if (cliCmd?.[1]) return `cli:${cliCmd[1]}`;

  const domain = body.match(
    /\[ax\]\s*(?:🪓\s*)?(ship-ci|memory|policy|workspace|plugin|lsp|ship|share|embed|action|cli)\b/,
  );
  if (domain?.[1]) {
    if (domain[1] === 'cli') {
      const nested = body.match(/\bcmd=([A-Za-z0-9_-]+)/);
      if (nested?.[1]) return `cli:${nested[1]}`;
    }
    return domain[1];
  }

  return null;
}

/** Live Logging pulse: a preflight row means context ranking ran. */
export function isContextRankEntry(entry: { tool: string | null }): boolean {
  return entry.tool === 'ax_preflight';
}

export function shouldPulseContextRank(
  entries: readonly { tool: string | null }[],
  live: boolean,
): boolean {
  return live && entries.some(isContextRankEntry);
}

/** Neural icons keep moving this long after the last live line of the turn. */
export const RANK_TURN_QUIET_MS = 60_000;

export type RankMotion = {
  turnId: string | null;
  entryId: string | null;
  untilMs: number;
};

export function rankMotionActive(motion: RankMotion, now: number): boolean {
  return motion.turnId != null && now < motion.untilMs;
}

export function rankStarActive(
  motion: RankMotion,
  entryId: string | null | undefined,
  now: number,
): boolean {
  return rankMotionActive(motion, now) && motion.entryId != null && entryId === motion.entryId;
}

function turnKey(turnId: string | null | undefined): string {
  return (turnId ?? '').trim();
}

/** Live lines of one turn keep the neural icons moving. History does not. */
export function nextRankMotion(
  current: RankMotion,
  lines: readonly { id?: string; turnId?: string | null; tool: string | null }[],
  live: boolean,
  now: number,
): RankMotion {
  if (!live || lines.length === 0) return current;
  let { turnId, entryId, untilMs } = current;
  for (const line of lines) {
    const key = turnKey(line.turnId);
    if (isContextRankEntry(line)) {
      if (key.length > 0) turnId = key;
      if (turnId != null && line.id) entryId = line.id;
      if (turnId != null) untilMs = now + RANK_TURN_QUIET_MS;
      continue;
    }
    if (turnId != null && key.length > 0 && key !== turnId) {
      turnId = null;
      entryId = null;
      untilMs = now;
      continue;
    }
    if (turnId != null && key.length > 0 && key === turnId) {
      untilMs = now + RANK_TURN_QUIET_MS;
    }
  }
  return { turnId, entryId, untilMs };
}

/** Exported for smoke / unit checks of TOOL column labeling. */
export function extractTraceTool(body: string): string | null {
  return extractTool(body);
}

/** Parse `key=value` pairs from a trace message (best-effort for the inspector). */
export function extractFields(message: string): { key: string; value: string }[] {
  const re = /\b([A-Za-z_][\w-]*)=/g;
  const hits: { key: string; valueStart: number }[] = [];
  let m: RegExpExecArray | null;
  while ((m = re.exec(message)) !== null) {
    hits.push({ key: m[1], valueStart: m.index + m[0].length });
  }
  if (hits.length === 0) return [];

  const fields: { key: string; value: string }[] = [];
  for (let i = 0; i < hits.length; i++) {
    // Value runs until the next `key=` occurrence (not merely whitespace),
    // so long `text=` / `args=` payloads stay intact.
    const nextKeyAt =
      i + 1 < hits.length
        ? (() => {
            const needle = `${hits[i + 1].key}=`;
            const idx = message.indexOf(needle, hits[i].valueStart);
            return idx >= 0 ? idx : message.length;
          })()
        : message.length;
    let value = message.slice(hits[i].valueStart, nextKeyAt).trim();
    if (
      (value.startsWith('"') && value.endsWith('"')) ||
      (value.startsWith("'") && value.endsWith("'"))
    ) {
      value = value.slice(1, -1);
    }
    fields.push({ key: hits[i].key, value: restoreLogNewlines(value) });
  }
  return fields;
}

export type FieldValueKind = 'bool' | 'number' | 'null' | 'json' | 'xml' | 'text';

/** Classify a field value for VS-style coloring / pretty formatting. */
export function classifyFieldValue(value: string): FieldValueKind {
  const t = value.trim();
  if (t === 'true' || t === 'false') return 'bool';
  if (t === 'null' || t === 'undefined') return 'null';
  if (/^-?\d+(\.\d+)?([eE][+-]?\d+)?$/.test(t)) return 'number';
  if (t.startsWith('{') || t.startsWith('[')) return 'json';
  if (t.startsWith('<') && /<\/?[A-Za-z_!?]/.test(t)) return 'xml';
  return 'text';
}

/** Restore newline markers used by the verbose logger so JSON can parse. */
export function restoreLogNewlines(s: string): string {
  return s.replace(/⏎/g, '\n').replace(/↵/g, '\n');
}

function lookLikeJson(s: string): boolean {
  const t = s.trim();
  return t.startsWith('{') || t.startsWith('[');
}

/** Best-effort JSON.parse for MCP args / preview / error payloads. */
export function tryParseJson(raw: string): unknown | null {
  const cleaned = restoreLogNewlines(raw).trim();
  if (!lookLikeJson(cleaned)) return null;
  try {
    return JSON.parse(cleaned);
  } catch {
    // Truncated previews often end with "…[N more bytes]" — strip and retry once.
    const stripped = cleaned.replace(/…\[\d+ more bytes]$/, '').trim();
    if (stripped !== cleaned && lookLikeJson(stripped)) {
      try {
        return JSON.parse(stripped);
      } catch {
        return null;
      }
    }
    return null;
  }
}

/**
 * Pull the primary payload blob from a trace line (args=, text=, message=)
 * and parse it when it is JSON from the agent/tool.
 */
type EntryKey = Pick<TraceEntry, 'kind' | 'message'> & { tool?: string | null };
type EntryMemo<T> = WeakMap<object, { kind: string; message: string; tool: string | null; value: T }>;

/**
 * Derived view of a trace entry, computed once per entry object. The Logging list renders
 * every row many times; this keeps it from re-parsing the same JSON payload. The cached
 * value is recomputed when the entry's kind, tool or message changes.
 */
export function memoByEntry<T>(cache: EntryMemo<T>, entry: EntryKey, compute: () => T): T {
  const tool = entry.tool ?? null;
  const hit = cache.get(entry);
  if (hit && hit.kind === entry.kind && hit.message === entry.message && hit.tool === tool) {
    return hit.value;
  }
  const value = compute();
  cache.set(entry, { kind: entry.kind, message: entry.message, tool, value });
  return value;
}

export function newEntryMemo<T>(): EntryMemo<T> {
  return new WeakMap();
}

const payloadMemo = newEntryMemo<unknown | null>();

/** Parsed JSON payload of the entry (shared per entry: treat it as read-only). */
export function extractPayloadJson(entry: TraceEntry): unknown | null {
  return memoByEntry(payloadMemo, entry, () => parsePayloadJson(entry));
}

function parsePayloadJson(entry: TraceEntry): unknown | null {
  const msg = entry.message;
  let candidate: string | null = null;
  switch (entry.kind) {
    case 'inbound':
      candidate = msg.match(/\bargs=(.+)$/)?.[1] ?? null;
      break;
    case 'preview':
      candidate = msg.match(/\btext=(.+)$/)?.[1] ?? null;
      break;
    case 'error':
      candidate = msg.match(/\bmessage=(.+)$/)?.[1] ?? null;
      break;
    default:
      break;
  }
  if (!candidate) return null;
  return tryParseJson(candidate);
}

/**
 * True when a parsed JSON payload is an object that owns a `query` property
 * (top-level). Nested keys like `params.query` do not count — MCP tool args
 * put the search string at the root (`{ "query": "…" }`).
 */
export function payloadHasQueryProp(value: unknown): boolean {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) {
    return false;
  }
  return Object.prototype.hasOwnProperty.call(value, 'query');
}

/** True when this log line's JSON payload includes a top-level `query` field. */
export function entryHasQueryPayload(entry: TraceEntry): boolean {
  return payloadHasQueryProp(extractPayloadJson(entry));
}

/**
 * Collect human-readable text options from JSON payload leaves and flat
 * `key=value` fields (`prompt`, `query`, `text`, `message`, `q`).
 */
export function entryTextPayloads(entry: TraceEntry): TextPayload[] {
  return cachedTextPayloads(entry).slice();
}

const textPayloadMemo = newEntryMemo<readonly TextPayload[]>();

function cachedTextPayloads(entry: TraceEntry): readonly TextPayload[] {
  return memoByEntry(textPayloadMemo, entry, () => collectTextPayloads(entry));
}

function collectTextPayloads(entry: TraceEntry): TextPayload[] {
  const out: TextPayload[] = [];
  const seen = new Set<string>();

  const push = (key: string, value: string) => {
    if (!isTextLeafKey(key)) return;
    const v = value.trim();
    if (!v) return;
    const leaf = asTextLeaf(key);
    const id = `${key}\0${v}`;
    if (seen.has(id)) return;
    seen.add(id);
    out.push({ key, leaf, value: v });
  };

  const payload = extractPayloadJson(entry);
  if (payload !== null) {
    for (const f of flattenPayload(payload)) {
      push(f.key, f.value);
    }
  }

  for (const f of extractFields(entry.message)) {
    // Skip JSON blobs handled via flattenPayload above
    if (f.key === 'args' || (f.key === 'text' && lookLikeJson(f.value))) continue;
    push(f.key, f.value);
  }

  out.sort((a, b) => {
    const depth = (k: string) => (k.match(/\./g) || []).length;
    const d = depth(a.key) - depth(b.key);
    if (d !== 0) return d;
    return TEXT_KEY_PRIORITY.indexOf(a.leaf) - TEXT_KEY_PRIORITY.indexOf(b.leaf);
  });
  return out;
}

/** True when the entry has any promoted text option (prompt/query/text/…). */
export function entryHasTextPayload(entry: TraceEntry): boolean {
  return cachedTextPayloads(entry).length > 0;
}

/** Best text payload for list summary: prompt > query > text > message > q. */
export function primaryTextPayload(entry: TraceEntry): TextPayload | null {
  const all = cachedTextPayloads(entry);
  if (all.length === 0) return null;
  for (const leaf of TEXT_KEY_PRIORITY) {
    const hit = all.find((p) => p.leaf === leaf);
    if (hit) return hit;
  }
  return all[0] ?? null;
}

function formatScalar(v: unknown, maxStr = 48): string {
  if (v === null) return 'null';
  if (v === undefined) return 'undefined';
  if (typeof v === 'boolean' || typeof v === 'number') return String(v);
  if (typeof v === 'string') {
    return v.length > maxStr ? `${v.slice(0, maxStr)}…` : v;
  }
  if (Array.isArray(v)) return v.length === 0 ? '[]' : `[${v.length}]`;
  if (typeof v === 'object') return '{…}';
  return String(v);
}

/** Compact one-line summary of a JSON object for list rows. */
export function summarizePayload(value: unknown, maxLen = 140): string {
  if (value === null || value === undefined) return '';
  if (typeof value !== 'object') return formatScalar(value, maxLen);
  if (Array.isArray(value)) {
    if (value.length === 0) return '[]';
    const head = value
      .slice(0, 3)
      .map((v) => formatScalar(v, 28))
      .join(', ');
    const more = value.length > 3 ? `, +${value.length - 3}` : '';
    return `[${head}${more}]`;
  }
  const obj = value as Record<string, unknown>;
  const parts: string[] = [];
  for (const [k, v] of Object.entries(obj)) {
    parts.push(`${k}=${formatScalar(v)}`);
    if (parts.join(' · ').length >= maxLen) break;
  }
  const joined = parts.join(' · ');
  return joined.length > maxLen ? `${joined.slice(0, maxLen - 1)}…` : joined;
}

/** Flatten nested JSON into dotted key paths for the inspector list. */
export function flattenPayload(
  value: unknown,
  prefix = '',
  out: { key: string; value: string }[] = [],
  depth = 0,
): { key: string; value: string }[] {
  if (depth > 8) {
    out.push({ key: prefix || '(root)', value: formatScalar(value, 80) });
    return out;
  }
  if (value !== null && typeof value === 'object' && !Array.isArray(value)) {
    const entries = Object.entries(value as Record<string, unknown>);
    if (entries.length === 0) {
      out.push({ key: prefix || '(root)', value: '{}' });
      return out;
    }
    for (const [k, v] of entries) {
      const path = prefix ? `${prefix}.${k}` : k;
      flattenPayload(v, path, out, depth + 1);
    }
    return out;
  }
  if (Array.isArray(value)) {
    if (value.length === 0) {
      out.push({ key: prefix || '(root)', value: '[]' });
      return out;
    }
    value.forEach((item, i) => {
      flattenPayload(item, `${prefix || 'item'}[${i}]`, out, depth + 1);
    });
    return out;
  }
  out.push({
    key: prefix || '(value)',
    value:
      typeof value === 'string'
        ? value
        : value === null
          ? 'null'
          : String(value),
  });
  return out;
}

export function prettyPayload(value: unknown): string {
  try {
    return JSON.stringify(value, null, 2);
  } catch {
    return String(value);
  }
}

/** One-line content for compact list rows (badge/tool shown separately). */
export function entryHeadline(entry: TraceEntry): string {
  const payload = extractPayloadJson(entry);
  if (payload !== null) {
    const summary = summarizePayload(payload);
    if (summary) return summary;
  }

  const msg = entry.message;
  switch (entry.kind) {
    case 'inbound': {
      const m = msg.match(/\bargs=(.+)$/);
      return m ? m[1] : msg.replace(/^inbound\s+/, '');
    }
    case 'enrich':
      return msg.replace(/^enrich\s+/, '');
    case 'outbound':
      // Timing / mode live in the Meta column via entryMeta().
      return '';
    case 'preview': {
      const t = msg.match(/\btext=(.+)$/);
      return t ? t[1] : msg.replace(/^outbound preview\s+/, '');
    }
    case 'error': {
      const m = msg.match(/\bmessage=(.+)$/);
      return m ? m[1] : msg.replace(/^error\s+/, '');
    }
    case 'internal':
      return msg.replace(/^internal\s+/, '');
    default:
      return msg;
  }
}

/** Secondary column: duration / size / mode for outbound-style rows. */
export function entryMeta(entry: TraceEntry): string {
  const msg = entry.message;
  switch (entry.kind) {
    case 'outbound': {
      const mode = msg.match(/\bmode=(\w+)/)?.[1];
      const dur = msg.match(/\bduration_ms=(\d+)/)?.[1];
      const chars = msg.match(/\btext_chars=(\d+)/)?.[1];
      return [mode, dur ? `${dur}ms` : null, chars ? `${chars}ch` : null]
        .filter(Boolean)
        .join(' · ');
    }
    case 'internal': {
      const inject = msg.match(/\binject_chars=(\d+)/)?.[1];
      const text = msg.match(/\btext_chars=(\d+)/)?.[1];
      return [inject ? `inj ${inject}` : null, text ? `txt ${text}` : null]
        .filter(Boolean)
        .join(' · ');
    }
    case 'preview': {
      const payload = extractPayloadJson(entry);
      if (payload !== null) {
        return payloadHasQueryProp(payload) ? 'json · query' : 'json';
      }
      const t = msg.match(/\btext=(.+)$/)?.[1];
      return t ? `${t.length}ch` : '';
    }
    case 'inbound': {
      const payload = extractPayloadJson(entry);
      if (payload === null) return '';
      return payloadHasQueryProp(payload) ? 'json · query' : 'json';
    }
    case 'error':
      return 'error';
    default:
      return '';
  }
}

/**
 * Group related events around a selected line: from the nearest preceding
 * inbound through the next inbound (exclusive). Lets the inspector show a
 * whole tool-call timeline on tap.
 */
export function findCallCluster(
  entries: TraceEntry[],
  index: number,
): { start: number; end: number; tool: string | null } {
  if (entries.length === 0 || index < 0 || index >= entries.length) {
    return { start: 0, end: 0, tool: null };
  }
  let start = index;
  while (start > 0 && entries[start].kind !== 'inbound') {
    start -= 1;
  }
  let end = start;
  for (let i = start + 1; i < entries.length; i++) {
    if (entries[i].kind === 'inbound') break;
    end = i;
  }
  if (index > end) end = index;
  return {
    start,
    end,
    tool: entries[start]?.tool ?? entries[index]?.tool ?? null,
  };
}

let entrySeq = 0;

/** Extract tool name from an `[ax-mcp] inbound tool=…` line. */
export function parseInboundTool(line: string): string | null {
  const m = line.match(/inbound tool=([A-Za-z0-9_:-]+)/);
  return m?.[1] ?? null;
}

/** Short label for status-bar display. */
export function summarizeTraceLine(line: string): string {
  const parsed = parseTraceEntry(line);
  if (parsed.kind === 'inbound') {
    const t = parseInboundTool(line);
    return t ?? 'inbound';
  }
  if (parsed.kind === 'enrich') {
    const em = line.match(/enrich (\w+)/);
    return em ? `enrich:${em[1]}` : 'enrich';
  }
  if (parsed.kind === 'outbound') {
    const om = line.match(/outbound tool=([A-Za-z0-9_:-]+)/);
    return om ? `out:${om[1]}` : 'outbound';
  }
  if (parsed.kind === 'error') {
    const erm = line.match(/error tool=([A-Za-z0-9_:-]+)/);
    return erm ? `err:${erm[1]}` : 'error';
  }
  return parsed.badge;
}

/**
 * Leading token of a trace body (after the `[ax]` / `[ax-mcp]` logger prefix) → kind.
 * MCP trace lines lead with their event (`inbound`, `outbound preview`, …); domain lines
 * lead with their domain (`memory remember ok …`). Free text later in the line never
 * decides the kind.
 */
const LEADING_KINDS: readonly [RegExp, TraceKind][] = [
  [/^inbound\b/, 'inbound'],
  [/^outbound preview\b/, 'preview'],
  [/^outbound\b/, 'outbound'],
  [/^internal\b/, 'internal'],
  [/^error\b/, 'error'],
  [/^enrich\b/, 'enrich'],
  [/^mcp-activity\b/, 'inbound'],
  [/^plugin\b/, 'plugin'],
  [/^lsp\b/, 'lsp'],
  [/^ship(?:-ci)?\b/, 'ship'],
  [/^share\b/, 'share'],
  [/^workspace\b/, 'workspace'],
  [/^embed\b/, 'embed'],
  [/^action\b/, 'action'],
  [/^memory\b/, 'memory'],
  [/^policy\b/, 'policy'],
  [/^cli\b/, 'cli'],
  [/^hook\b/, 'hook'],
  [/^agent\b/, 'agent'],
];

/** Explicit `source=` values (activity lines) → kind, used when the leading token is unknown. */
const SOURCE_KINDS: Readonly<Record<string, TraceKind>> = {
  cli: 'cli',
  hook: 'hook',
  agent: 'agent',
  mcp: 'inbound',
};

function classify(body: string): { kind: TraceKind; badge: string } {
  const lead = body.replace(/^\[(?:ax|ax-mcp)\]\s*/, '').replace(/^🪓\s*/, '').trimStart();
  for (const [pattern, kind] of LEADING_KINDS) {
    // MCP activity lines count as inbound but keep their own badge.
    if (pattern.test(lead)) return { kind, badge: lead.startsWith('mcp-activity') ? 'MCP' : TRACE_KIND_BADGES[kind] };
  }
  const source = lead.match(/(?:^|\s)source=([\w-]+)/)?.[1];
  const sourceKind = source ? SOURCE_KINDS[source] : undefined;
  if (sourceKind) return { kind: sourceKind, badge: source === 'mcp' ? 'MCP' : TRACE_KIND_BADGES[sourceKind] };
  return { kind: 'other', badge: TRACE_KIND_BADGES.other };
}

/** Exported for smoke / unit checks of domain kind mapping. */
export function classifyTraceBody(body: string): { kind: TraceKind; badge: string } {
  return classify(body);
}

function parseInstantMs(isoOrLegacy: {
  iso?: string;
  epochSecs?: number;
}): number | null {
  if (isoOrLegacy.iso) {
    const ms = Date.parse(isoOrLegacy.iso);
    return Number.isNaN(ms) ? null : ms;
  }
  if (typeof isoOrLegacy.epochSecs === 'number') {
    return isoOrLegacy.epochSecs * 1000;
  }
  return null;
}

/** Parse a raw log line into a structured UI entry. */
export function parseTraceEntry(raw: string): TraceEntry {
  entrySeq += 1;
  const id = `e${entrySeq}-${raw.length}`;
  let rest = raw.trim();
  let instantMs: number | null = null;
  let time = '';
  let day: string | null = null;

  const iso = rest.match(/^(\d{4}-\d{2}-\d{2}T[\d:.]+Z)\s+(.*)$/);
  if (iso) {
    instantMs = parseInstantMs({ iso: iso[1] });
    rest = iso[2];
  } else {
    const legacy = rest.match(/^ts=(\d+)\s+(.*)$/);
    if (legacy) {
      instantMs = parseInstantMs({ epochSecs: Number(legacy[1]) });
      rest = legacy[2];
    }
  }

  if (instantMs != null) {
    const formatted = formatInstantInZone(instantMs, activeTimeZone);
    time = formatted.time;
    day = formatted.day || null;
  }

  const originMatch = rest.match(/^\[node:([A-Za-z0-9_-]{1,128})\]\s*/);
  const origin = originMatch?.[1];
  if (originMatch) rest = rest.slice(originMatch[0].length);
  rest = rest.replace(/^\[ax-mcp\]\s*(?:🪓\s*)?/, '');
  const { kind, badge } = classify(rest);
  const message = withAxLogIcon(rest.replace(/⏎/g, '↵ '));
  const { sessionId, turnId } = traceIdsFromMessage(message);
  return {
    id,
    raw,
    time: time || '—',
    day,
    instantMs,
    kind,
    badge,
    message,
    tool: extractTool(message),
    origin,
    sessionId,
    turnId,
  };
}

/** Whether a raw log line should appear in the trace table. */
export function isTraceLogLine(data: string): boolean {
  const s = data.trim();
  if (!s) return false;
  return (
    s.includes('[ax-mcp]') ||
    s.includes('[ax]') ||
    /^ts=\d+\s/.test(s) ||
    /^\d{4}-\d{2}-\d{2}T/.test(s)
  );
}

/**
 * Most trace rows the Logging view keeps in memory. Past this the oldest rows
 * are dropped, so a tab left open through a long session stays fast.
 */
export const MCP_TRACE_MAX_ENTRIES = 5000;

/** Append newer rows; past `cap` the oldest rows are dropped (`trimmed`). */
export function appendTraceEntries(
  prev: TraceEntry[],
  batch: TraceEntry[],
  cap = MCP_TRACE_MAX_ENTRIES,
): { entries: TraceEntry[]; trimmed: boolean } {
  const total = prev.length + batch.length;
  if (total <= cap) return { entries: [...prev, ...batch], trimmed: false };
  if (batch.length >= cap) return { entries: batch.slice(batch.length - cap), trimmed: true };
  return { entries: [...prev.slice(total - cap), ...batch], trimmed: true };
}

/** Prepend an older day; past `cap` the oldest of those older rows are dropped. */
export function prependTraceEntries(
  older: TraceEntry[],
  prev: TraceEntry[],
  cap = MCP_TRACE_MAX_ENTRIES,
): { entries: TraceEntry[]; trimmed: boolean } {
  const room = Math.max(0, cap - prev.length);
  if (older.length <= room) return { entries: [...older, ...prev], trimmed: false };
  return { entries: [...older.slice(older.length - room), ...prev], trimmed: true };
}

export function traceEntriesFromLines(lines: string[]): TraceEntry[] {
  const out: TraceEntry[] = [];
  for (const data of lines) {
    if (!isTraceLogLine(data)) continue;
    out.push(parseTraceEntry(data));
  }
  return out;
}

/** Previous calendar day `YYYY-MM-DD` (UTC date math on the day string). */
export function previousCalendarDay(ymd: string): string {
  const [y, m, d] = ymd.split('-').map(Number);
  const dt = new Date(Date.UTC(y, m - 1, d));
  dt.setUTCDate(dt.getUTCDate() - 1);
  return dt.toISOString().slice(0, 10);
}

/**
 * Fetch the nearest dated log strictly before `beforeDay` (exclusive). The
 * server walks back past gaps (a day with no verbose activity, or a stale
 * daemon that mis-rotated) instead of only checking `beforeDay - 1`, so the
 * returned `day` may be several calendar days earlier than requested.
 */
export async function fetchMcpTraceChunk(beforeDay: string): Promise<{
  ok: boolean;
  day?: string | null;
  lines?: string[];
  hasOlder?: boolean;
  error?: string;
}> {
  const r = await fetch(`${MCP_TRACE_CHUNK_URL}?day=${encodeURIComponent(beforeDay)}`);
  if (!r.ok) {
    const body = (await r.json().catch(() => null)) as { error?: string } | null;
    return { ok: false, error: body?.error || `HTTP ${r.status}` };
  }
  return r.json() as Promise<{
    ok: boolean;
    day?: string | null;
    lines?: string[];
    hasOlder?: boolean;
    error?: string;
  }>;
}
