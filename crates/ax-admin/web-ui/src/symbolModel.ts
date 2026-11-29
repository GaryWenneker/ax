// One symbol as the Symbol page shows it: `ax_node` (source plus direct
// callers and callees), `ax_callers`, `ax_callees` and `ax_impact`. Servers
// send structured data for these only in full mode; by default the text is
// the answer, so both are read. Also the in-house syntax colouring.
import { hitFromLine, hitFromNode, hitsFromText, kindFrom, languageFromPath, shortName, type SymbolHit } from './searchModel.ts';

type Fields = Record<string, unknown>;
const fields = (v: unknown): Fields => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Fields) : {});
const str = (v: unknown): string => (typeof v === 'string' ? v : '');
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);

// ---------- Source ----------

export interface SourceLine {
  n: number;
  code: string;
}

export interface SourceView {
  lines: SourceLine[];
  /** Notes such as "changed since indexing" or "source not stored". */
  notes: string[];
  /** Set when the server cut the body short. */
  truncated: string | null;
}

const NUMBERED = /^(\d+)\t(.*)$/;

/** Numbered source ("12\tcode") as the server formats it; unnumbered lines count on from `startLine`. */
export function sourceFrom(raw: string, startLine = 1): SourceView {
  const lines: SourceLine[] = [];
  const notes: string[] = [];
  let truncated: string | null = null;
  const rows = raw.replace(/\r\n?/g, '\n').split('\n');
  while (rows.length && rows[rows.length - 1] === '') rows.pop();
  const numbered = rows.some((r) => NUMBERED.test(r));
  let next = startLine;
  for (const row of rows) {
    if (row.startsWith('...(truncated')) {
      truncated = row.replace(/^\.\.\.\(/, '').replace(/\)$/, '');
      continue;
    }
    const m = NUMBERED.exec(row);
    if (m) {
      next = Number(m[1]);
      lines.push({ n: next, code: m[2] ?? '' });
      next += 1;
    } else if (numbered && /^\(.*\)$/.test(row.trim())) {
      notes.push(row.trim().slice(1, -1));
    } else if (!numbered) {
      if (lines.length === 0 && /^\(.*\)$/.test(row.trim())) notes.push(row.trim().slice(1, -1));
      else lines.push({ n: next++, code: row });
    } else {
      // A numbered body never has bare lines, except a wrapped one: keep it with the previous line.
      const last = lines[lines.length - 1];
      if (last) last.code += `\n${row}`;
    }
  }
  return { lines, notes, truncated };
}

// ---------- ax_node ----------

export interface Neighbor extends SymbolHit {
  /** "calls", "references", … when the edge is direct. */
  edge: string | null;
  /** "extracted", "inferred" or "ambiguous". */
  confidence: string | null;
}

export interface SymbolEntry {
  hit: SymbolHit;
  signature: string;
  callers: Neighbor[];
  callees: Neighbor[];
  /** The full counts; the lists may be capped by the server. */
  callerCount: number;
  calleeCount: number;
  source: SourceView | null;
}

export interface NodeAnswer {
  summary: string;
  blastRadius: string;
  entries: SymbolEntry[];
}

function neighborFrom(value: unknown): Neighbor | null {
  const f = fields(value);
  // A neighbour is a node flattened together with its edge kind and confidence.
  const hit = hitFromNode(f.node ?? f);
  if (!hit) return null;
  return { ...hit, edge: str(f.edgeKind) || null, confidence: str(f.confidence) || null };
}

const neighborsOf = (v: unknown): Neighbor[] => (Array.isArray(v) ? v.map(neighborFrom).filter((n): n is Neighbor => n !== null) : []);

// "- crates/x.rs::name @ crates/x.rs:10-20 (Method) [calls · extracted]"
const NEIGHBOR_LINE = /^- (.+?) @ (.+):(\d+)-(\d+) \(([A-Za-z_]+)\)(?: \[([a-z_]+)(?: · ([a-z_]+))?\])?\s*$/;

export function neighborFromLine(line: string): Neighbor | null {
  const m = NEIGHBOR_LINE.exec(line.trim());
  if (!m) return null;
  const [, qualifiedName = '', file = '', start = '0', end = '0', kind = '', edge, confidence] = m;
  return {
    id: qualifiedName,
    name: shortName(qualifiedName),
    qualifiedName,
    kind: kindFrom(kind),
    language: languageFromPath(file),
    file,
    startLine: Number(start),
    endLine: Number(end),
    score: null,
    snippet: '',
    edge: edge ?? null,
    confidence: confidence ?? null,
  };
}

// "## Entry 1: crates/x.rs::name (Method) — crates/x.rs:10-20 [score: 9.000]"
const ENTRY_LINE = /^## Entry \d+: (.+?) \(([A-Za-z_]+)\) — (.+):(\d+)-(\d+)(?: \[score: (-?[\d.]+)\])?\s*$/;

function entriesFromText(text: string): NodeAnswer {
  const answer: NodeAnswer = { summary: '', blastRadius: '', entries: [] };
  let section: 'summary' | 'blast' | 'callers' | 'callees' | 'source' | 'other' = 'other';
  let entry: SymbolEntry | null = null;
  let source: string[] = [];
  const finish = () => {
    if (!entry) return;
    entry.source = source.length ? sourceFrom(source.join('\n'), entry.hit.startLine) : null;
    answer.entries.push(entry);
    entry = null;
    source = [];
  };
  for (const line of text.replace(/\r\n?/g, '\n').split('\n')) {
    if (section === 'source' && line !== '---') {
      source.push(line);
      continue;
    }
    const head = ENTRY_LINE.exec(line);
    if (head) {
      finish();
      const [, qualifiedName = '', kind = '', file = '', start = '0', end = '0', score] = head;
      entry = {
        hit: {
          id: qualifiedName, name: shortName(qualifiedName), qualifiedName, kind: kindFrom(kind), language: languageFromPath(file), file,
          startLine: Number(start), endLine: Number(end), score: score === undefined ? null : Number(score), snippet: '',
        },
        signature: '', callers: [], callees: [], callerCount: 0, calleeCount: 0, source: null,
      };
      section = 'other';
      continue;
    }
    if (line === '---') { finish(); section = 'other'; continue; }
    if (line === '## Summary') { section = 'summary'; continue; }
    if (line === '## Blast radius') { section = 'blast'; continue; }
    const list = /^### (Callers|Callees) \((\d+)\)$/.exec(line);
    if (list && entry) {
      section = list[1] === 'Callers' ? 'callers' : 'callees';
      if (section === 'callers') (entry as SymbolEntry).callerCount = Number(list[2]);
      else (entry as SymbolEntry).calleeCount = Number(list[2]);
      continue;
    }
    if (line === '### Source' && entry) { section = 'source'; continue; }
    if (line.startsWith('#')) { section = 'other'; continue; }
    if (section === 'summary' && line.trim()) answer.summary = answer.summary ? `${answer.summary} ${line.trim()}` : line.trim();
    else if (section === 'blast' && line.trim()) answer.blastRadius = answer.blastRadius ? `${answer.blastRadius} ${line.trim()}` : line.trim();
    else if (entry && line.startsWith('Signature: ')) (entry as SymbolEntry).signature = line.slice('Signature: '.length).trim();
    else if (entry && (section === 'callers' || section === 'callees')) {
      const n = neighborFromLine(line);
      if (n) (section === 'callers' ? (entry as SymbolEntry).callers : (entry as SymbolEntry).callees).push(n);
    }
  }
  finish();
  return answer;
}

/** The matches of an `ax_node` answer: structured entries first, the text otherwise. */
export function nodeFrom(structured: unknown, text: string): NodeAnswer {
  const f = fields(structured);
  if (Array.isArray(f.entries) && f.entries.some((e) => fields(e).node)) {
    const entries = f.entries
      .map((raw): SymbolEntry | null => {
        const e = fields(raw);
        const hit = hitFromNode(e.node, num(e.score));
        if (!hit) return null;
        const callers = neighborsOf(e.callers);
        const callees = neighborsOf(e.callees);
        return {
          hit,
          signature: str(fields(e.node).signature).trim(),
          callers,
          callees,
          callerCount: callers.length,
          calleeCount: callees.length,
          source: typeof e.source === 'string' ? sourceFrom(e.source, hit.startLine) : null,
        };
      })
      .filter((e): e is SymbolEntry => e !== null);
    return { summary: str(f.summary), blastRadius: str(f.blastRadius), entries };
  }
  return entriesFromText(text);
}

/** The entry that is exactly `name` (qualified name or id), else the best one. */
export function pickEntry(answer: NodeAnswer, name: string): SymbolEntry | null {
  return answer.entries.find((e) => e.hit.qualifiedName === name || e.hit.id === name) ?? answer.entries[0] ?? null;
}

// ---------- ax_callers / ax_callees ----------

/** Callers or callees (up to three hops) of `ax_callers` / `ax_callees`. */
export function relatedFrom(structured: unknown, text: string, key: 'callers' | 'callees'): SymbolHit[] {
  const list = fields(structured)[key];
  if (Array.isArray(list)) {
    const hits = list.map((n) => hitFromNode(n)).filter((h): h is SymbolHit => h !== null);
    if (hits.length > 0 || list.length === 0) return hits;
  }
  return hitsFromText(text);
}

// ---------- ax_impact ----------

export interface FileImpact {
  file: string;
  hits: SymbolHit[];
}

export interface Impact {
  nodeCount: number;
  edgeCount: number;
  hits: SymbolHit[];
  /** Files by number of affected symbols, most first. */
  files: FileImpact[];
  /** True when the server found no symbol with that name. */
  missing: boolean;
}

export function impactFrom(structured: unknown, text: string): Impact {
  const f = fields(structured);
  let hits: SymbolHit[];
  let nodeCount: number;
  let edgeCount: number;
  if (f.nodes && typeof f.nodes === 'object') {
    const values = Array.isArray(f.nodes) ? f.nodes : Object.values(fields(f.nodes));
    hits = values.map((n) => hitFromNode(n)).filter((h): h is SymbolHit => h !== null);
    hits.sort((a, b) => (a.file < b.file ? -1 : a.file > b.file ? 1 : a.startLine - b.startLine));
    nodeCount = hits.length;
    edgeCount = Array.isArray(f.edges) ? f.edges.length : 0;
  } else {
    hits = text.split('\n').map(hitFromLine).filter((h): h is SymbolHit => h !== null);
    const head = /node\(s\), (\d+) edge\(s\)/.exec(text);
    const nodes = /: (\d+) node\(s\)/.exec(text);
    nodeCount = nodes ? Number(nodes[1]) : hits.length;
    edgeCount = head ? Number(head[1]) : 0;
  }
  const byFile = new Map<string, SymbolHit[]>();
  for (const h of hits) byFile.set(h.file, [...(byFile.get(h.file) ?? []), h]);
  const files = [...byFile.entries()].map(([file, list]) => ({ file, hits: list })).sort((a, b) => b.hits.length - a.hits.length || (a.file < b.file ? -1 : 1));
  return { nodeCount, edgeCount, hits, files, missing: hits.length === 0 && /^No symbol matching/m.test(text) };
}

// ---------- Visited symbols ----------

/** Going back to a symbol on the trail cuts the trail there; a new one is added at the end. */
export function pushTrail(trail: readonly string[], name: string, max = 8): string[] {
  if (!name) return [...trail];
  const at = trail.indexOf(name);
  const next = at >= 0 ? trail.slice(0, at + 1) : [...trail, name];
  return next.slice(-max);
}

// ---------- Neighbourhood ----------

export interface Neighbourhood {
  callers: Neighbor[];
  callees: Neighbor[];
  moreCallers: number;
  moreCallees: number;
}

/** Direct edges first, at most `max` per side. */
export function neighbourhood(callers: readonly Neighbor[], callees: readonly Neighbor[], totals: { callers: number; callees: number }, max = 6): Neighbourhood {
  const pick = (list: readonly Neighbor[]) => [...list.filter((n) => n.edge !== null), ...list.filter((n) => n.edge === null)].slice(0, max);
  const shownCallers = pick(callers);
  const shownCallees = pick(callees);
  return {
    callers: shownCallers,
    callees: shownCallees,
    moreCallers: Math.max(totals.callers, callers.length) - shownCallers.length,
    moreCallees: Math.max(totals.callees, callees.length) - shownCallees.length,
  };
}

/** Plain hits as neighbours without edge information. */
export function asNeighbors(hits: readonly SymbolHit[]): Neighbor[] {
  return hits.map((h) => ({ ...h, edge: null, confidence: null }));
}

// ---------- Syntax colouring ----------

export type TokenClass = 'kw' | 'str' | 'com' | 'num' | 'type' | 'fn' | 'const' | 'attr' | 'plain';

export interface Token {
  text: string;
  cls: TokenClass;
}

/** What is still open at the end of a line: a block comment or a multi-line string. */
export type LexState = null | 'block' | 'str"""' | "str'''" | 'str`';

type Family = 'c' | 'hash' | 'dash' | 'markup' | 'plain';

const KEYWORDS: Record<string, readonly string[]> = {
  rust: ['as', 'async', 'await', 'break', 'const', 'continue', 'crate', 'dyn', 'else', 'enum', 'extern', 'false', 'fn', 'for', 'if', 'impl', 'in', 'let', 'loop', 'match', 'mod', 'move', 'mut', 'pub', 'ref', 'return', 'self', 'Self', 'static', 'struct', 'super', 'trait', 'true', 'type', 'unsafe', 'use', 'where', 'while'],
  js: ['async', 'await', 'break', 'case', 'catch', 'class', 'const', 'continue', 'debugger', 'default', 'delete', 'do', 'else', 'enum', 'export', 'extends', 'false', 'finally', 'for', 'from', 'function', 'if', 'implements', 'import', 'in', 'instanceof', 'interface', 'let', 'new', 'null', 'of', 'private', 'protected', 'public', 'readonly', 'return', 'static', 'super', 'switch', 'this', 'throw', 'true', 'try', 'type', 'typeof', 'undefined', 'var', 'void', 'while', 'yield', 'as', 'keyof', 'declare', 'abstract', 'override'],
  python: ['and', 'as', 'assert', 'async', 'await', 'break', 'class', 'continue', 'def', 'del', 'elif', 'else', 'except', 'False', 'finally', 'for', 'from', 'global', 'if', 'import', 'in', 'is', 'lambda', 'None', 'nonlocal', 'not', 'or', 'pass', 'raise', 'return', 'self', 'True', 'try', 'while', 'with', 'yield'],
  go: ['break', 'case', 'chan', 'const', 'continue', 'default', 'defer', 'else', 'fallthrough', 'for', 'func', 'go', 'goto', 'if', 'import', 'interface', 'map', 'package', 'range', 'return', 'select', 'struct', 'switch', 'type', 'var', 'nil', 'true', 'false'],
  c: ['abstract', 'auto', 'bool', 'break', 'case', 'catch', 'char', 'class', 'const', 'continue', 'default', 'delete', 'do', 'double', 'else', 'enum', 'extends', 'extern', 'false', 'final', 'finally', 'float', 'for', 'fun', 'func', 'if', 'implements', 'import', 'int', 'interface', 'internal', 'is', 'let', 'long', 'namespace', 'new', 'null', 'nil', 'object', 'override', 'package', 'private', 'protected', 'public', 'return', 'sealed', 'short', 'static', 'struct', 'super', 'switch', 'this', 'throw', 'throws', 'true', 'try', 'typedef', 'unsigned', 'using', 'val', 'var', 'virtual', 'void', 'volatile', 'when', 'while', 'async', 'await', 'self', 'guard', 'protocol', 'extension', 'function', 'echo', 'use', 'def', 'object', 'trait'],
  ruby: ['begin', 'class', 'def', 'do', 'else', 'elsif', 'end', 'ensure', 'false', 'if', 'module', 'nil', 'raise', 'rescue', 'return', 'self', 'then', 'true', 'unless', 'until', 'when', 'while', 'yield', 'require'],
  lua: ['and', 'break', 'do', 'else', 'elseif', 'end', 'false', 'for', 'function', 'if', 'in', 'local', 'nil', 'not', 'or', 'repeat', 'return', 'then', 'true', 'until', 'while'],
  sql: ['select', 'from', 'where', 'insert', 'into', 'update', 'delete', 'create', 'table', 'index', 'join', 'left', 'inner', 'on', 'and', 'or', 'not', 'null', 'as', 'group', 'by', 'order', 'limit', 'values', 'set', 'primary', 'key'],
  shell: ['if', 'then', 'else', 'elif', 'fi', 'for', 'in', 'do', 'done', 'case', 'esac', 'while', 'function', 'return', 'local', 'export'],
};

function setup(language: string): { family: Family; keywords: ReadonlySet<string>; backtick: boolean; triple: boolean; rust: boolean; caseless: boolean } {
  const pick = (family: Family, words: readonly string[] = [], extra: Partial<{ backtick: boolean; triple: boolean; rust: boolean; caseless: boolean }> = {}) => ({
    family, keywords: new Set(words), backtick: false, triple: false, rust: false, caseless: false, ...extra,
  });
  switch (language) {
    case 'rust': return pick('c', KEYWORDS.rust, { rust: true });
    case 'typescript': case 'tsx': case 'javascript': case 'jsx': case 'svelte': case 'vue': case 'astro':
      return pick('c', KEYWORDS.js, { backtick: true });
    case 'go': return pick('c', KEYWORDS.go, { backtick: true });
    case 'c': case 'cpp': case 'csharp': case 'java': case 'kotlin': case 'swift': case 'dart': case 'scala': case 'php': case 'objc': case 'pascal': case 'razor':
      return pick('c', KEYWORDS.c, { triple: language === 'kotlin' || language === 'swift' || language === 'dart' || language === 'scala' });
    case 'python': return pick('hash', KEYWORDS.python, { triple: true });
    case 'ruby': return pick('hash', KEYWORDS.ruby);
    case 'shell': case 'r': case 'yaml': case 'toml': case 'properties': return pick('hash', KEYWORDS.shell);
    case 'lua': case 'luau': return pick('dash', KEYWORDS.lua);
    case 'sql': return pick('dash', KEYWORDS.sql, { caseless: true });
    case 'xml': case 'html': case 'twig': case 'liquid': return pick('markup');
    default: return pick('plain');
  }
}

const IDENT_START = /[A-Za-z_$]/;
const IDENT = /[A-Za-z0-9_$]/;

/** Colours one line. `state` is what the previous line left open. */
export function highlightLine(code: string, language: string, state: LexState = null): { tokens: Token[]; state: LexState } {
  const lang = setup(language);
  const tokens: Token[] = [];
  const push = (text: string, cls: TokenClass) => {
    if (!text) return;
    const last = tokens[tokens.length - 1];
    if (last && last.cls === cls) last.text += text;
    else tokens.push({ text, cls });
  };
  let i = 0;
  let open: LexState = state;
  // Close what the previous line left open.
  const closeOpen = () => {
    if (!open) return;
    const end = open === 'block' ? '*/' : open.slice(3);
    const at = code.indexOf(end, i);
    if (at < 0) {
      push(code.slice(i), open === 'block' ? 'com' : 'str');
      i = code.length;
      return;
    }
    push(code.slice(i, at + end.length), open === 'block' ? 'com' : 'str');
    i = at + end.length;
    open = null;
  };
  closeOpen();
  if (lang.family === 'plain') {
    push(code.slice(i), 'plain');
    return { tokens, state: open };
  }
  if (lang.family === 'markup') {
    // Tags and attribute values only.
    const re = /(<!--.*?-->)|(<\/?[A-Za-z][\w:.-]*)|("[^"]*"|'[^']*')/g;
    let from = i;
    for (let m = re.exec(code); m; m = re.exec(code)) {
      if (m.index < from) continue;
      push(code.slice(from, m.index), 'plain');
      push(m[0], m[1] ? 'com' : m[2] ? 'kw' : 'str');
      from = m.index + m[0].length;
    }
    push(code.slice(from), 'plain');
    return { tokens, state: null };
  }
  while (i < code.length) {
    const ch = code[i] ?? '';
    const rest = code.slice(i);
    // Comments
    if ((lang.family === 'c' && rest.startsWith('//')) || (lang.family === 'hash' && ch === '#') || (lang.family === 'dash' && rest.startsWith('--'))) {
      push(rest, 'com');
      break;
    }
    if (lang.family === 'c' && rest.startsWith('/*')) {
      open = 'block';
      push('/*', 'com');
      i += 2;
      closeOpen();
      continue;
    }
    // Attributes and decorators
    if ((lang.rust && rest.startsWith('#[')) || (lang.rust && rest.startsWith('#!['))) {
      const end = code.indexOf(']', i);
      const stop = end < 0 ? code.length : end + 1;
      push(code.slice(i, stop), 'attr');
      i = stop;
      continue;
    }
    if (ch === '@' && IDENT_START.test(code[i + 1] ?? '')) {
      let j = i + 1;
      while (j < code.length && /[\w.]/.test(code[j] ?? '')) j += 1;
      push(code.slice(i, j), 'attr');
      i = j;
      continue;
    }
    // Strings
    if (lang.triple && (rest.startsWith('"""') || rest.startsWith("'''"))) {
      const quote = rest.slice(0, 3);
      open = quote === '"""' ? 'str"""' : "str'''";
      push(quote, 'str');
      i += 3;
      closeOpen();
      continue;
    }
    if (ch === '`' && lang.backtick) {
      open = 'str`';
      push('`', 'str');
      i += 1;
      closeOpen();
      continue;
    }
    if (ch === '"' || (ch === "'" && !lang.rust)) {
      let j = i + 1;
      while (j < code.length && code[j] !== ch) j += code[j] === '\\' ? 2 : 1;
      push(code.slice(i, Math.min(code.length, j + 1)), 'str');
      i = Math.min(code.length, j + 1);
      continue;
    }
    if (ch === "'" && lang.rust) {
      // A char literal, or a lifetime such as 'a.
      const lit = /^'(?:\\.[^']*|[^'\\])'/.exec(rest);
      if (lit) { push(lit[0], 'str'); i += lit[0].length; continue; }
      const life = /^'[A-Za-z_]\w*/.exec(rest);
      if (life) { push(life[0], 'type'); i += life[0].length; continue; }
    }
    // Numbers
    if (/[0-9]/.test(ch) && !IDENT.test(code[i - 1] ?? '')) {
      const m = /^(?:0[xob][0-9a-fA-F_]+|\d[\d_]*(?:\.\d[\d_]*)?(?:[eE][+-]?\d+)?)[A-Za-z0-9_]*/.exec(rest);
      const text = m ? m[0] : ch;
      push(text, 'num');
      i += text.length;
      continue;
    }
    // Words
    if (IDENT_START.test(ch)) {
      let j = i + 1;
      while (j < code.length && IDENT.test(code[j] ?? '')) j += 1;
      const word = code.slice(i, j);
      const after = code.slice(j).trimStart();
      const isKw = lang.keywords.has(lang.caseless ? word.toLowerCase() : word);
      let cls: TokenClass = 'plain';
      if (isKw) cls = 'kw';
      else if (after.startsWith('(') || (lang.rust && after.startsWith('!'))) cls = 'fn';
      else if (/^[A-Z][A-Z0-9_]+$/.test(word) && word.length > 1) cls = 'const';
      else if (/^[A-Z]/.test(word)) cls = 'type';
      push(word, cls);
      i = j;
      continue;
    }
    push(ch, 'plain');
    i += 1;
  }
  return { tokens, state: open };
}

/** Colours every line, carrying open comments and strings from one line to the next. */
export function highlightSource(lines: readonly string[], language: string): Token[][] {
  let state: LexState = null;
  return lines.map((line) => {
    const out = highlightLine(line, language, state);
    state = out.state;
    return out.tokens;
  });
}
