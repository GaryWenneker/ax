// `ax_explore` as the Explore page shows it. The server sends the full answer
// as text (summary, blast radius, one block per symbol with callers, callees
// and numbered source) and only a compact entry index as structured content.
// The text is parsed here; anything that does not parse stays readable as text.

type Fields = Record<string, unknown>;
const fields = (v: unknown): Fields => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Fields) : {});
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
const str = (v: unknown): string => (typeof v === 'string' ? v : '');

export interface Neighbor {
  name: string;
  file: string;
  line: number | null;
  kind: string;
  /** Edge kind for a direct neighbour, such as "calls". Empty for a transitive one. */
  edge: string;
  confidence: string;
}

export interface SourceLine {
  /** Line number in the file, null for a note line. */
  n: number | null;
  text: string;
}

export interface ExploreEntry {
  rank: number;
  name: string;
  kind: string;
  file: string;
  startLine: number | null;
  endLine: number | null;
  score: number | null;
  signature: string;
  callers: Neighbor[];
  callersTotal: number;
  callees: Neighbor[];
  calleesTotal: number;
  source: SourceLine[];
  /** Stale or unavailable source, said by the server before the lines. */
  sourceNote: string;
  /** The server cut the source (line or character cap). */
  sourceCut: boolean;
  /** The answer itself was cut inside this entry. */
  partial: boolean;
}

export interface ExploreAnswer {
  query: string;
  summary: string;
  blastRadius: string;
  entries: ExploreEntry[];
  /** Free text that is not in the explore layout, such as a synthesised answer. */
  prose: string;
  /** The reply ended in an `[ax context cache]` footer: only its head arrived. */
  truncated: boolean;
  cacheId: string | null;
}

const FOOTER = '[ax context cache]';

/** Splits the context-cache footer (or a bare stub) off a reply. */
export function splitCacheFooter(text: string): { body: string; truncated: boolean; cacheId: string | null } {
  const at = text.startsWith(FOOTER) ? 0 : text.indexOf(`\n${FOOTER}`);
  if (at < 0) return { body: text, truncated: false, cacheId: null };
  const footer = text.slice(at);
  const id = /\bid=(cc_[0-9a-f]{8,64})/.exec(footer)?.[1] ?? null;
  return { body: text.slice(0, at).replace(/\s+$/, ''), truncated: true, cacheId: id };
}

/** The last segment of a qualified name: `a::b::run` and `A.run` both give `run`. */
export function shortName(qualified: string): string {
  const parts = qualified.split(/::|\.|#|\//).filter(Boolean);
  return parts[parts.length - 1] ?? qualified;
}

const ENTRY = /^## Entry (\d+): (.+?) \(([\w-]+)\) — (.+):(-?\d+)-(-?\d+) \[score: ([^\]]+)\]\s*$/;
const NEIGHBOR = /^- (.+?) @ (.+):(-?\d+)-(-?\d+) \(([\w-]+)\)(?: \[([^\]]+)\])?\s*$/;
const LIST_HEAD = /^### (Callers|Callees) \((\d+)\)\s*$/;
const NUMBERED = /^(\d+)\t(.*)$/;
const CUT = /^\.\.\.\(truncated\b/;

function section(body: string, title: string): string {
  const re = new RegExp(`^## ${title}\\n([\\s\\S]*?)(?=^## |(?![\\s\\S]))`, 'm');
  return (re.exec(body)?.[1] ?? '').trim();
}

function neighborFrom(line: string): Neighbor | null {
  const m = NEIGHBOR.exec(line);
  if (!m) return null;
  const [edge = '', confidence = ''] = (m[6] ?? '').split('·').map((s) => s.trim());
  return { name: m[1] ?? '', file: m[2] ?? '', line: Number(m[3]), kind: m[5] ?? '', edge, confidence };
}

function parseEntry(header: RegExpExecArray, lines: string[], closed: boolean): ExploreEntry {
  const entry: ExploreEntry = {
    rank: Number(header[1]),
    name: header[2] ?? '',
    kind: header[3] ?? '',
    file: header[4] ?? '',
    startLine: Number(header[5]),
    endLine: Number(header[6]),
    score: Number.isFinite(Number(header[7])) ? Number(header[7]) : null,
    signature: '',
    callers: [],
    callersTotal: 0,
    callees: [],
    calleesTotal: 0,
    source: [],
    sourceNote: '',
    sourceCut: false,
    partial: !closed,
  };
  let mode: 'head' | 'Callers' | 'Callees' | 'source' = 'head';
  const notes: string[] = [];
  for (const line of lines) {
    if (mode !== 'source') {
      const list = LIST_HEAD.exec(line);
      if (list) {
        mode = list[1] === 'Callers' ? 'Callers' : 'Callees';
        if (mode === 'Callers') entry.callersTotal = Number(list[2]);
        else entry.calleesTotal = Number(list[2]);
        continue;
      }
      if (line.trim() === '### Source') {
        mode = 'source';
        continue;
      }
      if (mode === 'head') {
        if (line.startsWith('Signature: ')) entry.signature = line.slice('Signature: '.length).trim();
        continue;
      }
      const neighbor = neighborFrom(line);
      if (neighbor) (mode === 'Callers' ? entry.callers : entry.callees).push(neighbor);
      continue;
    }
    const numbered = NUMBERED.exec(line);
    if (numbered) entry.source.push({ n: Number(numbered[1]), text: numbered[2] ?? '' });
    else if (CUT.test(line)) entry.sourceCut = true;
    else if (entry.source.length === 0) {
      if (line.trim()) notes.push(line.trim());
    } else entry.source.push({ n: null, text: line });
  }
  // Blank lines after the last source line are layout, not source.
  while (entry.source.length > 0 && entry.source[entry.source.length - 1]?.n === null && !entry.source[entry.source.length - 1]?.text.trim()) entry.source.pop();
  entry.sourceNote = notes.join(' ');
  return entry;
}

/** Entries from the explore text layout. Empty when the text is in another shape. */
export function parseExploreText(body: string, truncated = false): ExploreEntry[] {
  const lines = body.split('\n');
  const entries: ExploreEntry[] = [];
  let header: RegExpExecArray | null = null;
  let chunk: string[] = [];
  const flush = (closed: boolean) => {
    if (header) entries.push(parseEntry(header, chunk, closed));
    header = null;
    chunk = [];
  };
  for (const line of lines) {
    const m = ENTRY.exec(line);
    if (m) {
      flush(true);
      header = m;
      continue;
    }
    if (!header) continue;
    if (line === '---') {
      flush(true);
      continue;
    }
    chunk.push(line);
  }
  // An entry without its closing rule was cut by the context cache.
  if (header) flush(!truncated);
  return entries;
}

function neighborsFrom(value: unknown): Neighbor[] {
  if (!Array.isArray(value)) return [];
  return value.flatMap((item): Neighbor[] => {
    const f = fields(item);
    const name = str(f.qualifiedName) || str(f.name);
    if (!name) return [];
    return [{ name, file: str(f.filePath), line: num(f.startLine), kind: str(f.kind), edge: str(f.edgeKind), confidence: str(f.confidence) }];
  });
}

/** Entries from structured content: the compact index, or full entries when the server sends them. */
export function entriesFromStructured(value: unknown): ExploreEntry[] {
  if (!Array.isArray(value)) return [];
  return value.flatMap((item, index): ExploreEntry[] => {
    const f = fields(item);
    const node = fields(f.node);
    const full = Object.keys(node).length > 0;
    const name = full ? str(node.qualifiedName) || str(node.name) : str(f.name);
    if (!name) return [];
    const callers = neighborsFrom(f.callers);
    const callees = neighborsFrom(f.callees);
    const source = str(f.source)
      .split('\n')
      .flatMap((line): SourceLine[] => {
        const m = NUMBERED.exec(line);
        return m ? [{ n: Number(m[1]), text: m[2] ?? '' }] : [];
      });
    return [{
      rank: index + 1,
      name,
      kind: full ? str(node.kind) : '',
      file: full ? str(node.filePath) : str(f.file),
      startLine: num(full ? node.startLine : f.startLine),
      endLine: num(full ? node.endLine : f.endLine),
      score: num(f.score),
      signature: full ? str(node.signature) : '',
      callers,
      callersTotal: callers.length,
      callees,
      calleesTotal: callees.length,
      source,
      sourceNote: '',
      sourceCut: /\n\.\.\.\(truncated\b/.test(str(f.source)),
      partial: false,
    }];
  });
}

/** The whole answer: parsed text first, structured content to fill gaps. */
export function exploreFrom(structured: unknown, text: string): ExploreAnswer {
  const s = fields(structured);
  const { body, truncated, cacheId } = splitCacheFooter(text);
  const fromText = parseExploreText(body, truncated);
  const fromStructured = entriesFromStructured(s.entries);
  const looksLikeExplore = /^# (Explore|Node): /m.test(body);
  const query = str(s.query) || (/^# (?:Explore|Node): (.*)$/m.exec(body)?.[1] ?? '').trim();
  const summary = str(s.summary) || (looksLikeExplore ? section(body, 'Summary') : '');
  const blastRadius = str(s.blastRadius) || (looksLikeExplore ? section(body, 'Blast radius') : '');
  let entries = fromText.length > 0 ? fromText : fromStructured;
  // The text is cut: the structured index still knows the entries that did not arrive.
  if (fromText.length > 0 && fromStructured.length > fromText.length) {
    entries = [...fromText, ...fromStructured.slice(fromText.length)];
  }
  const prose = looksLikeExplore ? '' : body.trim();
  return { query, summary, blastRadius, entries, prose, truncated, cacheId: cacheId ?? (str(s.contextCacheId) || null) };
}

/** Puts a question on top of the history, without duplicates. */
export function rememberQuestion(history: readonly string[], question: string, max = 12): string[] {
  const q = question.trim();
  if (!q) return [...history];
  return [q, ...history.filter((h) => h.trim().toLowerCase() !== q.toLowerCase())].slice(0, max);
}

export const STARTER_QUESTIONS: readonly string[] = [
  'How is the configuration loaded?',
  'Where are errors handled?',
  'What happens at startup?',
  'How is a request authenticated?',
];

/** Suggestions: questions the architecture analysis proposed first, then starters; nothing already asked. */
export function suggestionsFrom(proposed: readonly string[], history: readonly string[], max = 6): string[] {
  const asked = new Set(history.map((h) => h.trim().toLowerCase()));
  const out: string[] = [];
  for (const q of [...proposed, ...STARTER_QUESTIONS]) {
    const key = q.trim().toLowerCase();
    if (!key || asked.has(key) || out.some((o) => o.toLowerCase() === key)) continue;
    out.push(q.trim());
    if (out.length >= max) break;
  }
  return out;
}

const KIND_ICONS: Record<string, string> = {
  function: 'symbol-method',
  method: 'symbol-method',
  class: 'symbol-class',
  struct: 'symbol-structure',
  interface: 'symbol-interface',
  trait: 'symbol-interface',
  variable: 'symbol-variable',
  component: 'symbol-class',
  route: 'globe',
  table: 'table',
  file: 'file',
  doc: 'book',
};

/** The codicon for a node kind ("Function", "method", …). */
export const kindIcon = (kind: string): string => KIND_ICONS[kind.toLowerCase()] ?? 'symbol-misc';

/** Markdown code spans in suggested questions become plain text in an input. */
export function plainQuestion(q: string): string {
  return q.replace(/`([^`]*)`/g, '$1');
}
