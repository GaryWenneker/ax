// Symbol search (`ax_search`) as the Search page shows it. Servers send the
// hits as structured data only in full mode; by default the text is the
// answer, one line per hit, so both are read here. Nothing is cast on trust.

type Fields = Record<string, unknown>;
const fields = (v: unknown): Fields => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Fields) : {});
const str = (v: unknown): string => (typeof v === 'string' ? v : '');
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);

export interface SymbolHit {
  /** Stable key: the node id, or the qualified name when there is none. */
  id: string;
  name: string;
  qualifiedName: string;
  /** snake_case, e.g. "function", "enum_member". */
  kind: string;
  language: string;
  file: string;
  startLine: number;
  endLine: number;
  score: number | null;
  /** Signature, highlight or first docstring line, when the server sent one. */
  snippet: string;
  /** How the hit was found, when not by its name alone (set by `mergeHits`). */
  found?: HitSource;
}

/**
 * `name`: the word search; `meaning`: the active search-by-meaning model; `both`: either way;
 * `term`: the word search on a term the answer model suggested.
 */
export type HitSource = 'name' | 'meaning' | 'both' | 'term';

/** "EnumMember", "enum_member" and "enum member" all read as "enum_member". */
export function kindFrom(raw: unknown): string {
  const text = str(raw).trim();
  if (!text) return 'symbol';
  return text
    .replace(/([a-z0-9])([A-Z])/g, '$1_$2')
    .replace(/[\s-]+/g, '_')
    .toLowerCase();
}

/** "enum_member" → "enum member". */
export function kindLabel(kind: string): string {
  return kind.replace(/_/g, ' ');
}

const KIND_ICONS: Record<string, string> = {
  function: 'symbol-method',
  method: 'symbol-method',
  class: 'symbol-class',
  struct: 'symbol-structure',
  interface: 'symbol-interface',
  trait: 'symbol-interface',
  protocol: 'symbol-interface',
  enum: 'symbol-enum',
  enum_member: 'symbol-enum-member',
  type_alias: 'symbol-type-parameter',
  constant: 'symbol-constant',
  variable: 'symbol-variable',
  property: 'symbol-property',
  field: 'symbol-field',
  module: 'symbol-namespace',
  namespace: 'symbol-namespace',
  parameter: 'symbol-parameter',
  file: 'file-code',
  doc: 'book',
  route: 'globe',
  component: 'symbol-misc',
  test: 'beaker',
  table: 'table',
  import: 'package',
  export: 'export',
};

export function kindIcon(kind: string): string {
  return KIND_ICONS[kind] ?? 'symbol-misc';
}

/** Kinds that open as a symbol; files and documents do not have callers. */
export function isCodeKind(kind: string): boolean {
  return kind !== 'file' && kind !== 'doc';
}

const EXTENSIONS: Record<string, string> = {
  rs: 'rust', ts: 'typescript', mts: 'typescript', cts: 'typescript', tsx: 'tsx', js: 'javascript', mjs: 'javascript', cjs: 'javascript', jsx: 'jsx',
  py: 'python', go: 'go', java: 'java', c: 'c', h: 'c', cc: 'cpp', cpp: 'cpp', cxx: 'cpp', hpp: 'cpp', cs: 'csharp', cshtml: 'razor', razor: 'razor',
  php: 'php', rb: 'ruby', swift: 'swift', kt: 'kotlin', kts: 'kotlin', dart: 'dart', svelte: 'svelte', vue: 'vue', astro: 'astro', liquid: 'liquid',
  pas: 'pascal', scala: 'scala', lua: 'lua', luau: 'luau', m: 'objc', mm: 'objc', r: 'r', yaml: 'yaml', yml: 'yaml', twig: 'twig', xml: 'xml',
  properties: 'properties', md: 'markdown', mdx: 'markdown', json: 'json', toml: 'toml', sql: 'sql', sh: 'shell', css: 'css', html: 'html',
};

/** The language of a file, from its extension. */
export function languageFromPath(path: string): string {
  const base = path.split(/[\\/]/).pop() ?? '';
  const dot = base.lastIndexOf('.');
  if (dot < 0) return 'unknown';
  return EXTENSIONS[base.slice(dot + 1).toLowerCase()] ?? 'unknown';
}

/** "crates/a/src/lib.rs::Parser.parse" → "Parser.parse". */
export function shortName(qualified: string): string {
  const at = qualified.lastIndexOf('::');
  const tail = at >= 0 ? qualified.slice(at + 2) : qualified;
  return tail || qualified;
}

/** The file name without its folders. */
export function baseName(path: string): string {
  return path.split(/[\\/]/).pop() || path;
}

/** One hit from a structured node, as `ax_search`, `ax_callers` and `ax_impact` send them in full mode. */
export function hitFromNode(value: unknown, score: number | null = null, snippet = ''): SymbolHit | null {
  const n = fields(value);
  const qualifiedName = str(n.qualifiedName) || str(n.name);
  const file = str(n.filePath);
  if (!qualifiedName) return null;
  const docLine = str(n.docstring).split('\n').map((l) => l.trim()).find(Boolean) ?? '';
  return {
    id: str(n.id) || qualifiedName,
    name: str(n.name) || shortName(qualifiedName),
    qualifiedName,
    kind: kindFrom(n.kind),
    language: str(n.language) || languageFromPath(file),
    file,
    startLine: num(n.startLine) ?? 0,
    endLine: num(n.endLine) ?? num(n.startLine) ?? 0,
    score,
    snippet: snippet || str(n.signature).trim() || docLine,
  };
}

// "- crates/x.rs::name — crates/x.rs:10-20 (Function) [score 3.00]"
const HIT_LINE = /^- (.+?) — (.+):(\d+)-(\d+) \(([A-Za-z_]+)\)(?: \[score (-?[\d.]+)\])?\s*$/;

/** One hit from a text line of `ax_search`, `ax_callers`, `ax_callees` or `ax_impact`. */
export function hitFromLine(line: string): SymbolHit | null {
  const m = HIT_LINE.exec(line.trim());
  if (!m) return null;
  const [, qualifiedName = '', file = '', start = '0', end = '0', kind = '', score] = m;
  const parsedScore = score === undefined ? null : Number(score);
  return {
    id: qualifiedName,
    name: shortName(qualifiedName),
    qualifiedName,
    kind: kindFrom(kind),
    language: languageFromPath(file),
    file,
    startLine: Number(start),
    endLine: Number(end),
    score: parsedScore !== null && Number.isFinite(parsedScore) ? parsedScore : null,
    snippet: '',
  };
}

/** Every hit line of a text answer, in order, without duplicates. */
export function hitsFromText(text: string): SymbolHit[] {
  const seen = new Set<string>();
  const out: SymbolHit[] = [];
  for (const line of text.split('\n')) {
    const hit = hitFromLine(line);
    if (hit && !seen.has(hit.id)) {
      seen.add(hit.id);
      out.push(hit);
    }
  }
  return out;
}

export interface SearchAnswer {
  hits: SymbolHit[];
  /** True when the hits came from the structured data rather than the text. */
  structured: boolean;
}

/** The hits of an `ax_search` answer: structured results first, the text otherwise. */
export function searchFrom(structured: unknown, text: string): SearchAnswer {
  const results = fields(structured).results;
  if (Array.isArray(results)) {
    const hits = results
      .map((r) => {
        const f = fields(r);
        const highlight = Array.isArray(f.highlights) ? f.highlights.map(str).find(Boolean) ?? '' : '';
        return hitFromNode(f.node, num(f.score), highlight);
      })
      .filter((h): h is SymbolHit => h !== null);
    if (hits.length > 0 || results.length === 0) return { hits, structured: true };
  }
  return { hits: hitsFromText(text), structured: false };
}

export interface Facet {
  value: string;
  count: number;
}

function countBy(hits: readonly SymbolHit[], key: (h: SymbolHit) => string): Facet[] {
  const counts = new Map<string, number>();
  for (const h of hits) counts.set(key(h), (counts.get(key(h)) ?? 0) + 1);
  return [...counts.entries()]
    .map(([value, count]) => ({ value, count }))
    .sort((a, b) => b.count - a.count || (a.value < b.value ? -1 : 1));
}

export function facetsOf(hits: readonly SymbolHit[]): { kinds: Facet[]; languages: Facet[]; files: number } {
  return {
    kinds: countBy(hits, (h) => h.kind),
    languages: countBy(hits, (h) => h.language),
    files: new Set(hits.map((h) => h.file)).size,
  };
}

export interface HitFilter {
  kinds: string[];
  languages: string[];
}

export const NO_HIT_FILTER: HitFilter = { kinds: [], languages: [] };

/** An empty list lets everything through. */
export function filterHits(hits: readonly SymbolHit[], filter: HitFilter): SymbolHit[] {
  return hits.filter((h) => (filter.kinds.length === 0 || filter.kinds.includes(h.kind)) && (filter.languages.length === 0 || filter.languages.includes(h.language)));
}

/** Adds or removes `value`. */
export function toggled(list: readonly string[], value: string): string[] {
  return list.includes(value) ? list.filter((v) => v !== value) : [...list, value];
}

export type GroupBy = 'none' | 'kind' | 'file';

export interface HitGroup {
  key: string;
  label: string;
  hits: SymbolHit[];
}

/** Groups keep the order of their first hit, so the best hit leads. */
export function groupHits(hits: readonly SymbolHit[], by: GroupBy): HitGroup[] {
  if (by === 'none') return hits.length ? [{ key: '', label: '', hits: [...hits] }] : [];
  const groups = new Map<string, HitGroup>();
  for (const h of hits) {
    const key = by === 'kind' ? h.kind : h.file;
    const group = groups.get(key) ?? { key, label: by === 'kind' ? kindLabel(key) : key, hits: [] };
    group.hits.push(h);
    groups.set(key, group);
  }
  return [...groups.values()];
}

/** The newest query first, no duplicates (ignoring case), at most `max`. */
export function pushRecent(list: readonly string[], query: string, max = 8): string[] {
  const q = query.trim();
  if (!q) return [...list];
  return [q, ...list.filter((x) => x.toLowerCase() !== q.toLowerCase())].slice(0, max);
}

export interface TextPart {
  text: string;
  match: boolean;
}

/** Splits `text` around every case-insensitive occurrence of `query`. */
export function matchParts(text: string, query: string): TextPart[] {
  const q = query.trim().toLowerCase();
  if (!q) return [{ text, match: false }];
  const lower = text.toLowerCase();
  const parts: TextPart[] = [];
  let from = 0;
  for (let at = lower.indexOf(q); at >= 0; at = lower.indexOf(q, from)) {
    if (at > from) parts.push({ text: text.slice(from, at), match: false });
    parts.push({ text: text.slice(at, at + q.length), match: true });
    from = at + q.length;
  }
  if (from < text.length) parts.push({ text: text.slice(from), match: false });
  return parts.length ? parts : [{ text, match: false }];
}

// ---------- Search by meaning (an active embedding model) ----------

/** The `meaning` block of `ax_search {semantic: true}`. */
export interface MeaningAnswer {
  available: boolean;
  model: string | null;
  modelName: string | null;
  indexed: number;
  total: number;
  indexing: boolean;
  hits: SymbolHit[];
  /** Why it is off, when it is. */
  reason: string | null;
}

// "By meaning (Multilingual E5 small (int8), 120 of 400 symbols indexed, indexing):"
const MEANING_HEAD = /^By meaning \((.+), (\d+) of (\d+) symbols indexed(, indexing)?\):\s*$/;
const MEANING_LINE = /^- (.+?) — (.+):(\d+)-(\d+) \(([A-Za-z_]+)\) \[meaning (-?[\d.]+)\]\s*$/;

/** The meaning block: the structured one when sent, else read from the text. `null` when the answer has none. */
export function meaningFrom(structured: unknown, text: string): MeaningAnswer | null {
  const block = fields(fields(structured).meaning);
  if (typeof block.available === 'boolean') {
    const results = Array.isArray(block.results) ? block.results : [];
    return {
      available: block.available,
      model: str(block.model) || null,
      modelName: str(block.modelName) || null,
      indexed: num(block.indexed) ?? 0,
      total: num(block.total) ?? 0,
      indexing: block.indexing === true,
      hits: results.map((r) => hitFromNode(fields(r).node, num(fields(r).score))).filter((h): h is SymbolHit => h !== null),
      reason: str(block.reason) || str(block.error) || null,
    };
  }
  const lines = text.split('\n');
  const at = lines.findIndex((l) => l.startsWith('By meaning'));
  if (at < 0) return null;
  const head = MEANING_HEAD.exec(lines[at]!.trim());
  if (!head) {
    const off = /^By meaning: off \((.*)\)\s*$/.exec(lines[at]!.trim());
    return { available: false, model: null, modelName: null, indexed: 0, total: 0, indexing: false, hits: [], reason: off?.[1] ?? null };
  }
  const hits: SymbolHit[] = [];
  for (const line of lines.slice(at + 1)) {
    const m = MEANING_LINE.exec(line.trim());
    if (!m) continue;
    const [, qualifiedName = '', file = '', start = '0', end = '0', kind = '', score = '0'] = m;
    hits.push({ id: qualifiedName, name: shortName(qualifiedName), qualifiedName, kind: kindFrom(kind), language: languageFromPath(file), file, startLine: Number(start), endLine: Number(end), score: Number(score), snippet: '' });
  }
  return { available: true, model: null, modelName: head[1] ?? null, indexed: Number(head[2]), total: Number(head[3]), indexing: head[4] !== undefined, hits, reason: null };
}

/** A query in plain words ("where is the password checked") rather than a name. */
export function looksNatural(query: string): boolean {
  const q = query.trim();
  if (/[_:()<>{}[\]=]|\w\.\w/.test(q)) return false;
  const words = q.split(/\s+/).filter((w) => /\p{L}/u.test(w));
  return words.length >= 2;
}

const RRF_K = 60;
const keyOf = (h: SymbolHit) => `${h.file}|${h.qualifiedName}`;

/**
 * The word hits and the hits by meaning as one list, each marked with how it was found.
 * A name query keeps the word hits first; a query in plain words is ordered by
 * reciprocal-rank fusion, so a symbol found both ways leads. Hits of suggested terms
 * come last. Without meaning hits or terms the word hits come back as they were.
 */
export function mergeHits(words: readonly SymbolHit[], meaning: readonly SymbolHit[], query: string, terms: readonly SymbolHit[] = []): SymbolHit[] {
  if (meaning.length === 0 && terms.length === 0) return [...words];
  const byKey = new Map<string, { hit: SymbolHit; word: number | null; meaning: number | null }>();
  words.forEach((hit, i) => { if (!byKey.has(keyOf(hit))) byKey.set(keyOf(hit), { hit, word: i, meaning: null }); });
  meaning.forEach((hit, i) => {
    const seen = byKey.get(keyOf(hit));
    if (seen) { if (seen.meaning === null) seen.meaning = i; } else byKey.set(keyOf(hit), { hit, word: null, meaning: i });
  });
  const natural = looksNatural(query);
  const rows = [...byKey.values()].map((r, order) => ({
    ...r,
    order,
    fused: (r.word === null ? 0 : 1 / (RRF_K + r.word + 1)) + (r.meaning === null ? 0 : 1 / (RRF_K + r.meaning + 1)),
  }));
  if (natural) rows.sort((a, b) => b.fused - a.fused || a.order - b.order);
  const out = rows.map((r) => ({ ...r.hit, found: (r.word !== null && r.meaning !== null ? 'both' : r.meaning !== null ? 'meaning' : 'name') as HitSource }));
  const seen = new Set(out.map(keyOf));
  for (const hit of terms) {
    if (seen.has(keyOf(hit))) continue;
    seen.add(keyOf(hit));
    out.push({ ...hit, found: 'term' });
  }
  return out;
}

/** "Multilingual E5 small (int8)" → "Multilingual E5 small". */
export function modelShortName(name: string | null): string {
  return (name ?? '').replace(/\s*\([^)]*\)\s*$/, '').trim() || 'the model';
}

/** "120 of 400 symbols" while indexing, nothing once all are in. */
export function coverageLine(m: MeaningAnswer): string {
  if (!m.available || m.total === 0 || m.indexed >= m.total) return '';
  const pct = Math.floor((m.indexed * 100) / m.total);
  return `${m.indexed.toLocaleString('en-GB')} of ${m.total.toLocaleString('en-GB')} symbols indexed (${pct}%)`;
}

/** What the answer model reads about each hit: numbered in this order. */
export function answerSymbols(hits: readonly SymbolHit[], max = 6): { kind: string; name: string; file: string; signature: string }[] {
  return hits.slice(0, max).map((h) => ({ kind: kindLabel(h.kind), name: h.qualifiedName.includes('::') ? shortName(h.qualifiedName) : h.name, file: `${h.file}:${h.startLine}`, signature: h.snippet }));
}

/** `[1]`, `[2][3]` in an answer, as the numbers they cite (1-based), in order, without duplicates. */
export function citedNumbers(text: string): number[] {
  const out: number[] = [];
  for (const m of text.matchAll(/\[(\d{1,2})\]/g)) {
    const n = Number(m[1]);
    if (n > 0 && !out.includes(n)) out.push(n);
  }
  return out;
}

/** The terms of a finished terms job (`poll` sends them as `terms`), at most 8. */
export function termsFrom(raw: unknown): string[] {
  const list = fields(raw).terms;
  if (!Array.isArray(list)) return [];
  return list.map(str).map((t) => t.trim()).filter((t) => t.length >= 3).slice(0, 8);
}

/**
 * The evidence the answer model reads, line for line as ax builds it
 * (`code::evidence_context` in ax-neural): "[n] kind name (file:line): signature".
 * The answer is checked against it (rule model-answers-grounded).
 */
export function codeEvidence(symbols: readonly { kind: string; name: string; file: string; signature: string }[]): string {
  if (symbols.length === 0) return '(nothing found)\n';
  return symbols.map((s, i) => {
    const detail = s.signature.trim().slice(0, 220);
    return `[${i + 1}] ${s.kind.trim()} ${s.name.trim()} (${s.file.trim()})${detail ? `: ${detail}` : ''}\n`;
  }).join('');
}

/** While the model writes: only its finished lines, so a half-written name is never shown or checked. */
export function finishedLines(text: string, done: boolean): string {
  if (done) return text;
  const at = text.lastIndexOf('\n');
  return at < 0 ? '' : text.slice(0, at);
}
