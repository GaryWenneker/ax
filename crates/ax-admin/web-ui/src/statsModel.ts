// Index statistics (`ax_status`), cache counts (`ax_cache_status`) and the
// outcome of index operations (`ax_sync`, `ax_index`, `ax_policy_index`) as
// ax-admin shows them. Every field is checked on its own; when the structured
// answer is missing, the numbers are read from the result text instead.

type Fields = Record<string, unknown>;
import { UI_LOCALE } from './locale.ts';
const fields = (v: unknown): Fields => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Fields) : {});
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
const str = (v: unknown): string => (typeof v === 'string' ? v : '');
const bool = (v: unknown): boolean | null => (typeof v === 'boolean' ? v : null);
const pick = (f: Fields, ...keys: string[]): unknown => {
  for (const key of keys) if (f[key] !== undefined && f[key] !== null) return f[key];
  return undefined;
};

/** A time stamp in milliseconds; values that look like seconds are scaled. Zero and junk give null. */
export function toMillis(v: unknown): number | null {
  const n = typeof v === 'string' && v.trim() !== '' && !Number.isNaN(Number(v)) ? Number(v) : num(v);
  if (n === null) {
    if (typeof v === 'string') {
      const parsed = Date.parse(v);
      return Number.isNaN(parsed) ? null : parsed;
    }
    return null;
  }
  if (n <= 0) return null;
  return n < 1e12 ? n * 1000 : n;
}

export interface Row {
  label: string;
  value: number;
}

/** `{ rust: 3, go: 1 }` as rows, largest first, ties by name. Non-numbers are dropped. */
export function rowsFrom(v: unknown): Row[] {
  return Object.entries(fields(v))
    .map(([label, value]) => ({ label, value: num(value) ?? 0 }))
    .filter((row) => row.value > 0)
    .sort((a, b) => b.value - a.value || a.label.localeCompare(b.label));
}

/** Keeps the first `max - 1` rows and adds the rest up as "other". */
export function topRows(rows: readonly Row[], max: number): Row[] {
  if (rows.length <= max) return rows.slice();
  const head = rows.slice(0, Math.max(1, max - 1));
  const rest = rows.slice(head.length).reduce((sum, row) => sum + row.value, 0);
  return [...head, { label: 'other', value: rest }];
}

export interface PendingFile {
  path: string;
  firstSeenMs: number | null;
  lastSeenMs: number | null;
  indexing: boolean;
}

export interface IndexStats {
  files: number;
  nodes: number;
  edges: number;
  dbSizeBytes: number | null;
  /** Newest index write, in milliseconds: when the graph last changed. */
  lastUpdated: number | null;
  /** Last sync or index, also one that changed nothing: when the index was last confirmed current. */
  lastChecked: number | null;
  unresolved: number | null;
  resolution: { total: number; resolved: number; unresolved: number } | null;
  source: { stored: number; expected: number } | null;
  languages: Row[];
  nodeKinds: Row[];
  edgeKinds: Row[];
  docs: Row[];
  pending: PendingFile[];
  policy: { indexed: boolean; rules: number; skills: number; mode: string } | null;
  /** A recorded database incident: `ok === false` blocks writers. */
  integrity: { ok: boolean | null; message: string } | null;
  version: string;
}

function countFromText(text: string, label: RegExp): number | null {
  const m = label.exec(text);
  return m?.[1] ? Number(m[1].replace(/[,_\s]/g, '')) : null;
}

/** `ax_status`: `{ stats: GraphStats, lastIndexedAt, pendingFiles, integrity, policy? }`, or the stats flat. */
export function indexStatsFrom(structured: unknown, text = ''): IndexStats | null {
  const top = fields(structured);
  const s = Object.keys(fields(top.stats)).length > 0 ? fields(top.stats) : top;
  const nodes = num(pick(s, 'nodeCount', 'node_count')) ?? countFromText(text, /Nodes:\s*([\d,_]+)/i);
  const edges = num(pick(s, 'edgeCount', 'edge_count')) ?? countFromText(text, /Edges:\s*([\d,_]+)/i);
  const files = num(pick(s, 'fileCount', 'file_count')) ?? countFromText(text, /(?:Code )?files:\s*([\d,_]+)/i);
  if (nodes === null && edges === null && files === null) return null;

  const total = num(pick(s, 'resolutionTotal', 'resolution_total'));
  const resolved = num(pick(s, 'resolutionResolved', 'resolution_resolved'));
  const stored = num(pick(s, 'sourceStoredFiles', 'source_stored_files'));
  const expected = num(pick(s, 'sourceExpectedFiles', 'source_expected_files'));
  const policy = fields(top.policy);
  const integrity = fields(top.integrity);
  const pendingRaw = pick(top, 'pendingFiles', 'pending_files');
  const lastUpdated = toMillis(pick(s, 'lastUpdated', 'last_updated')) ?? toMillis(pick(top, 'lastIndexedAt', 'last_indexed_at'));

  return {
    files: files ?? 0,
    nodes: nodes ?? 0,
    edges: edges ?? 0,
    dbSizeBytes: num(pick(s, 'dbSizeBytes', 'db_size_bytes')),
    lastUpdated,
    lastChecked: toMillis(pick(s, 'lastChecked', 'last_checked')),
    unresolved: num(pick(s, 'unresolvedRefCount', 'unresolved_ref_count')),
    resolution: total !== null && total > 0
      ? { total, resolved: resolved ?? 0, unresolved: num(pick(s, 'resolutionUnresolved', 'resolution_unresolved')) ?? Math.max(0, total - (resolved ?? 0)) }
      : null,
    source: expected !== null && expected > 0 ? { stored: stored ?? 0, expected } : null,
    languages: rowsFrom(pick(s, 'filesByLanguage', 'files_by_language')),
    nodeKinds: rowsFrom(pick(s, 'nodesByKind', 'nodes_by_kind')),
    edgeKinds: rowsFrom(pick(s, 'edgesByKind', 'edges_by_kind')),
    docs: rowsFrom(pick(s, 'docsByExtension', 'docs_by_extension')),
    pending: Array.isArray(pendingRaw)
      ? pendingRaw
          .map((p) => (typeof p === 'string' ? { path: p } : fields(p)))
          .map((p) => ({
            path: str(p.path),
            firstSeenMs: toMillis(pick(p, 'firstSeenMs', 'first_seen_ms')),
            lastSeenMs: toMillis(pick(p, 'lastSeenMs', 'last_seen_ms')),
            indexing: p.indexing === true,
          }))
          .filter((p) => p.path)
      : [],
    policy: Object.keys(policy).length > 0
      ? { indexed: policy.indexed === true, rules: num(policy.rules) ?? 0, skills: num(policy.skills) ?? 0, mode: str(policy.mode) }
      : null,
    integrity: Object.keys(integrity).length > 0
      ? { ok: bool(integrity.ok), message: str(pick(integrity, 'message', 'error', 'detail', 'reason')) }
      : null,
    version: str(pick(top, 'version', 'axVersion', 'serverVersion') ?? pick(s, 'version')),
  };
}

export interface CacheStatus {
  group: string;
  context: {
    enabled: boolean | null;
    threshold: number | null;
    rows: number;
    storedTokens: number;
    expired: number;
    sessionRows: number;
    sessionStoredTokens: number;
    sessionInlineTokens: number;
    error: string;
  };
  tokens: {
    entries: number;
    capacity: number | null;
    hits: number;
    misses: number;
    evictions: number;
    tokenizer: string;
    lockOk: boolean | null;
    /** Hits out of all lookups, 0–100, or null before the first lookup. */
    hitRate: number | null;
  };
}

/** `ax_cache_status`: `{ group, context: {...}, tokenCache: {...} }`. */
export function cacheStatusFrom(structured: unknown): CacheStatus | null {
  const top = fields(structured);
  const c = fields(top.context);
  const t = fields(pick(top, 'tokenCache', 'token_cache'));
  if (Object.keys(c).length === 0 && Object.keys(t).length === 0) return null;
  const hits = num(t.hits) ?? 0;
  const misses = num(t.misses) ?? 0;
  return {
    group: str(top.group),
    context: {
      enabled: bool(c.enabled),
      threshold: num(c.threshold),
      rows: num(c.rows) ?? 0,
      storedTokens: num(pick(c, 'storedTokens', 'stored_tokens')) ?? 0,
      expired: num(c.expired) ?? 0,
      sessionRows: num(pick(c, 'sessionRows', 'session_rows')) ?? 0,
      sessionStoredTokens: num(pick(c, 'sessionStoredTokens', 'session_stored_tokens')) ?? 0,
      sessionInlineTokens: num(pick(c, 'sessionInlineTokens', 'session_inline_tokens')) ?? 0,
      error: str(c.error),
    },
    tokens: {
      entries: num(t.entries) ?? 0,
      capacity: num(t.capacity),
      hits,
      misses,
      evictions: num(t.evictions) ?? 0,
      tokenizer: str(t.tokenizer),
      lockOk: bool(pick(t, 'lockOk', 'lock_ok')),
      hitRate: hits + misses > 0 ? (hits / (hits + misses)) * 100 : null,
    },
  };
}

/** "1.4 MB". */
export function bytes(n: number | null): string {
  if (n === null || !Number.isFinite(n) || n < 0) return '–';
  if (n < 1024) return `${n} B`;
  const units = ['KB', 'MB', 'GB', 'TB'];
  let v = n / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i += 1;
  }
  return `${v >= 100 ? Math.round(v) : v.toFixed(1).replace(/\.0$/, '')} ${units[i]}`;
}

export type Freshness = 'fresh' | 'recent' | 'stale' | 'unknown';

/** Under an hour is fresh, under a day recent, older is stale. */
export function freshness(at: number | null, now = Date.now()): Freshness {
  if (at === null) return 'unknown';
  const age = now - at;
  if (age < 3_600_000) return 'fresh';
  if (age < 86_400_000) return 'recent';
  return 'stale';
}

/** When the index was last known current: the later of its last check and its last change. */
export function lastKnownCurrent(stats: Pick<IndexStats, 'lastUpdated' | 'lastChecked'>): number | null {
  const times = [stats.lastUpdated, stats.lastChecked].filter((t): t is number => t !== null && t > 0);
  return times.length > 0 ? Math.max(...times) : null;
}

/** When the index was last known current, and whether a check said so or its last change. */
export interface IndexAge {
  at: number;
  /** A sync compared the index with the files at `at`; false: `at` is the last change. */
  checked: boolean;
}

/**
 * The age a page gives for the index. A sync that changed nothing still
 * confirms it, so an index of files nobody edited is not "updated 3 days ago".
 */
export function indexAge(stats: Pick<IndexStats, 'lastUpdated' | 'lastChecked'>): IndexAge | null {
  const at = lastKnownCurrent(stats);
  if (at === null) return null;
  const checked = stats.lastChecked !== null && stats.lastChecked > 0 && stats.lastChecked >= (stats.lastUpdated ?? 0);
  return { at, checked };
}

/** Share in percent, 0 when there is no whole. */
export function percent(part: number, whole: number): number {
  return whole > 0 ? (part / whole) * 100 : 0;
}

// ---------- Operations ----------

export interface RunOutcome {
  filesIndexed: number | null;
  /** As the server measured it. */
  durationMs: number | null;
  rulesIndexed: number | null;
  skillsIndexed: number | null;
  force: boolean;
}

/** `ax_sync` / `ax_index` / `ax_policy_index`: their counts, from the data or the text. */
export function runOutcomeFrom(structured: unknown, text = ''): RunOutcome {
  const f = fields(structured);
  const files = /(?:Synced|Indexed)\s+(\d+)\s+file/i.exec(text);
  const ms = /in\s+(\d+)\s*ms/i.exec(text);
  const policy = /(\d+)\s+rules?,\s*(\d+)\s+skills?/i.exec(text);
  return {
    filesIndexed: num(pick(f, 'filesIndexed', 'files_indexed')) ?? (files?.[1] ? Number(files[1]) : null),
    durationMs: num(pick(f, 'durationMs', 'duration_ms')) ?? (ms?.[1] ? Number(ms[1]) : null),
    rulesIndexed: num(pick(f, 'rulesIndexed', 'rules_indexed')) ?? (policy?.[1] ? Number(policy[1]) : null),
    skillsIndexed: num(pick(f, 'skillsIndexed', 'skills_indexed')) ?? (policy?.[2] ? Number(policy[2]) : null),
    force: f.force === true || /\(force\)|force=true/i.test(text),
  };
}

/** One line for the run history, e.g. "12 files in 840 ms". */
export function outcomeLine(o: RunOutcome): string {
  const parts: string[] = [];
  if (o.filesIndexed !== null) parts.push(`${o.filesIndexed.toLocaleString(UI_LOCALE)} ${o.filesIndexed === 1 ? 'file' : 'files'}`);
  if (o.rulesIndexed !== null) parts.push(`${o.rulesIndexed} ${o.rulesIndexed === 1 ? 'rule' : 'rules'}`);
  if (o.skillsIndexed !== null) parts.push(`${o.skillsIndexed} ${o.skillsIndexed === 1 ? 'skill' : 'skills'}`);
  const head = parts.join(', ');
  if (o.durationMs === null) return head;
  const time = o.durationMs >= 1000 ? `${(o.durationMs / 1000).toFixed(1)} s` : `${o.durationMs} ms`;
  return head ? `${head} in ${time}` : time;
}
