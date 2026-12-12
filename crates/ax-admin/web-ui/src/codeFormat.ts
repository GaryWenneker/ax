// Text a call sent or answered, made readable: JSON pretty-printed (also a slice
// of a larger JSON that does not parse on its own, such as an ax_expand page),
// XML put on lines, Markdown recognised. Pure functions, so the tests run in node.

/** What a text is, in the order it is recognised. */
export type TextKind = 'json' | 'json-fragment' | 'xml' | 'markdown' | 'plain';

export interface ShownText {
  kind: TextKind;
  /** The text to show: pretty-printed for JSON and one-line XML, else as given. */
  text: string;
  /** For a JSON fragment: `text` coloured, as escaped HTML with highlight.js class names. */
  html?: string;
}

type TokenKind = 'open' | 'close' | 'comma' | 'colon' | 'string' | 'number' | 'literal' | 'word';
interface Token { kind: TokenKind; text: string; key?: boolean }

const NUMBER = /^-?\d+(\.\d+)?([eE][+-]?\d+)?$/;
const LITERAL = /^(true|false|null)$/;

/**
 * The tokens of a JSON text, also when it starts or ends in the middle of
 * something. With `inString` the text is read as starting inside a string,
 * up to its first unescaped quote.
 */
function tokenize(text: string, inString: boolean): Token[] {
  const tokens: Token[] = [];
  let i = 0;
  const readString = (from: number, quoted: boolean): number => {
    let j = from;
    while (j < text.length) {
      const c = text[j];
      if (c === '\\') { j += 2; continue; }
      if (c === '"') { j += 1; break; }
      j += 1;
    }
    const end = Math.min(j, text.length);
    tokens.push({ kind: 'string', text: text.slice(quoted ? from - 1 : from, end) });
    return end;
  };
  if (inString) i = readString(0, false);
  while (i < text.length) {
    const c = text[i]!;
    if (c === ' ' || c === '\n' || c === '\r' || c === '\t') { i += 1; continue; }
    if (c === '{' || c === '[') { tokens.push({ kind: 'open', text: c }); i += 1; continue; }
    if (c === '}' || c === ']') { tokens.push({ kind: 'close', text: c }); i += 1; continue; }
    if (c === ',') { tokens.push({ kind: 'comma', text: c }); i += 1; continue; }
    if (c === ':') { tokens.push({ kind: 'colon', text: c }); i += 1; continue; }
    if (c === '"') { i = readString(i + 1, true); continue; }
    let j = i;
    while (j < text.length && !/[\s{}[\],:"]/.test(text[j]!)) j += 1;
    const word = text.slice(i, j);
    tokens.push({ kind: NUMBER.test(word) ? 'number' : LITERAL.test(word) ? 'literal' : 'word', text: word });
    i = j;
  }
  for (let t = 0; t < tokens.length; t++) {
    if (tokens[t]!.kind === 'string' && tokens[t + 1]?.kind === 'colon') tokens[t]!.key = true;
  }
  return tokens;
}

const VALUE: ReadonlySet<TokenKind> = new Set(['string', 'number', 'literal', 'word']);

/** How badly the tokens read as JSON: bare words and values that follow each other without a comma. */
function badness(tokens: Token[]): number {
  let bad = 0;
  tokens.forEach((token, t) => {
    // A cut-off number or literal at either end is not a mistake.
    if (token.kind === 'word' && t !== 0 && t !== tokens.length - 1) bad += 1;
    const next = tokens[t + 1];
    if (next && VALUE.has(token.kind) && VALUE.has(next.kind)) bad += 1;
    if (next && token.kind === 'close' && (next.kind === 'open' || VALUE.has(next.kind))) bad += 1;
  });
  return bad;
}

/** The tokens of a JSON fragment, or null when the text does not read as JSON. */
function fragmentTokens(text: string): Token[] | null {
  const body = text.trim();
  if (body.length < 2) return null;
  const outside = tokenize(body, false);
  const inside = body.includes('"') ? tokenize(body, true) : null;
  const tokens = inside && badness(inside) < badness(outside) ? inside : outside;
  const structural = tokens.filter((t) => t.kind === 'open' || t.kind === 'close').length;
  const keys = tokens.filter((t) => t.key).length;
  const strings = tokens.filter((t) => t.kind === 'string').length;
  if (structural === 0 || (keys === 0 && strings < 2 && !/^[[{]/.test(body))) return null;
  // Prose with a brace in it is not JSON.
  if (badness(tokens) > Math.max(2, tokens.length * 0.05)) return null;
  return tokens;
}

function escapeHtml(text: string): string {
  return text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
}

const CLASS: Readonly<Record<TokenKind, string>> = {
  open: 'hljs-punctuation', close: 'hljs-punctuation', comma: 'hljs-punctuation', colon: 'hljs-punctuation',
  string: 'hljs-string', number: 'hljs-number', literal: 'hljs-literal', word: '',
};

/**
 * A JSON text that need not be whole, pretty-printed: a line break and indent
 * after `{`, `[` and `,`, before `]` and `}`. A slice that starts deep inside
 * the document is indented as deep as its closing brackets show. Null when the
 * text does not read as JSON.
 */
export function formatJsonFragment(text: string): { text: string; html: string } | null {
  const tokens = fragmentTokens(text);
  if (!tokens) return null;
  // Start as deep as the slice closes more than it opens.
  let depth = 0;
  let lowest = 0;
  for (const t of tokens) {
    if (t.kind === 'open') depth += 1;
    else if (t.kind === 'close') { depth -= 1; lowest = Math.min(lowest, depth); }
  }
  depth = -lowest;
  let plain = '';
  let html = '';
  const put = (piece: string, cls = '') => {
    plain += piece;
    html += cls ? `<span class="${cls}">${escapeHtml(piece)}</span>` : escapeHtml(piece);
  };
  const newline = () => put(`\n${'  '.repeat(depth)}`);
  if (depth > 0) put('  '.repeat(depth));
  tokens.forEach((t, n) => {
    const next = tokens[n + 1];
    if (t.kind === 'close') {
      depth = Math.max(0, depth - 1);
      if (n > 0 && tokens[n - 1]!.kind !== 'open') newline();
      put(t.text, CLASS.close);
      return;
    }
    if (t.kind === 'open') {
      put(t.text, CLASS.open);
      depth += 1;
      if (next && next.kind !== 'close') newline();
      return;
    }
    if (t.kind === 'comma') { put(t.text, CLASS.comma); newline(); return; }
    if (t.kind === 'colon') { put(': ', CLASS.colon); return; }
    put(t.text, t.key ? 'hljs-attr' : CLASS[t.kind]);
  });
  return { text: plain, html };
}

/** The JSON text pretty-printed when it parses whole, else null. */
export function formatJson(text: string): string | null {
  const body = text.trim();
  if (!/^[[{]/.test(body)) return null;
  try {
    return JSON.stringify(JSON.parse(body), null, 2);
  } catch {
    return null;
  }
}

const TAG = /<\/?[A-Za-z][\w:.-]*(\s[^<>]*)?\/?>|<\?[^<>]*\?>|<!--[\s\S]*?-->|<!\[CDATA\[[\s\S]*?\]\]>|<![^<>]*>/g;

/**
 * XML or HTML, whole or a piece of it: an XML declaration or doctype, a tag
 * closed again, or at least two tags (a slice can hold an end tag without its
 * start).
 */
export function looksLikeXml(text: string): boolean {
  const body = text.trim();
  if (/^<\?xml[\s?]/.test(body) || /^<!DOCTYPE\s/i.test(body)) return true;
  if (/<([A-Za-z][\w:.-]*)(\s[^<>]*)?>[\s\S]*?<\/\1\s*>/.test(body)) return true;
  return (body.match(TAG) ?? []).length >= 2;
}

/**
 * XML on one long line, put on lines: one element per line, indented by depth;
 * an element that holds only short text stays on one line. A slice that closes
 * more than it opens starts indented. Text with line breaks is kept as it is.
 */
export function formatXml(text: string): string {
  const body = text.trim();
  if (body.includes('\n') || body.length < 120) return text;
  type Piece = { kind: 'open' | 'close' | 'self' | 'text'; text: string };
  const pieces: Piece[] = [];
  let last = 0;
  TAG.lastIndex = 0;
  for (let m = TAG.exec(body); m; m = TAG.exec(body)) {
    const between = body.slice(last, m.index).trim();
    if (between) pieces.push({ kind: 'text', text: between });
    const tag = m[0];
    pieces.push({ kind: tag.startsWith('</') ? 'close' : tag.endsWith('/>') || /^<[?!]/.test(tag) ? 'self' : 'open', text: tag });
    last = TAG.lastIndex;
  }
  const rest = body.slice(last).trim();
  if (rest) pieces.push({ kind: 'text', text: rest });
  let depth = 0;
  let lowest = 0;
  for (const p of pieces) {
    if (p.kind === 'open') depth += 1;
    else if (p.kind === 'close') { depth -= 1; lowest = Math.min(lowest, depth); }
  }
  depth = -lowest;
  const lines: string[] = [];
  for (let n = 0; n < pieces.length; n++) {
    const p = pieces[n]!;
    const a = pieces[n + 1];
    const b = pieces[n + 2];
    // <name>short text</name> on one line.
    if (p.kind === 'open' && a?.kind === 'text' && b?.kind === 'close' && a.text.length <= 80) {
      lines.push(`${'  '.repeat(depth)}${p.text}${a.text}${b.text}`);
      n += 2;
      continue;
    }
    if (p.kind === 'close') depth = Math.max(0, depth - 1);
    lines.push(`${'  '.repeat(depth)}${p.text}`);
    if (p.kind === 'open') depth += 1;
  }
  return lines.join('\n');
}

/** True when the text carries Markdown: a heading, a list, a fence, a link, bold or inline code. */
export function looksLikeMarkdown(text: string): boolean {
  const lines = text.split(/\r?\n/);
  let marks = 0;
  for (const line of lines) {
    if (/^#{1,6}\s+\S/.test(line) || /^\s*```/.test(line) || /^\s*~~~/.test(line)) return true;
    if (/^\s*([-*]|\d+[.)])\s+\S/.test(line)) marks += 1;
  }
  if (/\[[^\]\n]+\]\((https?:\/\/|mailto:)[^)\s]+\)/.test(text)) return true;
  if (/\*\*[^*\n]+\*\*/.test(text)) marks += 1;
  if (/`[^`\n]+`/.test(text)) marks += 1;
  return marks >= 2;
}

/**
 * What a text is and how to show it: JSON (whole or a fragment), then XML, then
 * Markdown, else plain text.
 */
/** Text with every tag removed, repeated until none is left (a removal can join two halves into a new tag). Used for detection only. */
function withoutTags(text: string): string {
  let prev = text;
  for (;;) {
    const next = prev.replace(TAG, '');
    if (next === prev) return next;
    prev = next;
  }
}

export function shownText(text: string): ShownText {
  const json = formatJson(text);
  if (json !== null) return { kind: 'json', text: json };
  const body = text.trim();
  // A slice of JSON opens with a bracket, a quote, or the end of a string or value.
  if (!body.startsWith('<')) {
    const fragment = formatJsonFragment(text);
    if (fragment) return { kind: 'json-fragment', ...fragment };
  }
  if (looksLikeXml(text) && !looksLikeMarkdown(withoutTags(text))) return { kind: 'xml', text: formatXml(text) };
  if (looksLikeMarkdown(text)) return { kind: 'markdown', text };
  return { kind: 'plain', text };
}
