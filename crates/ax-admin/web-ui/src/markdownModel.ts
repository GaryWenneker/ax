// Tool results are compact Markdown or plain text with numbered source lines.
// This parser turns that text into a small block model. Rendering builds React
// elements from the model, so tool output can never inject markup.

import { fenceMarker, splitWikiLinks, type WikiLink } from './linkModel.ts';

export type Inline =
  | { kind: 'text' | 'code'; text: string }
  /** `inline` is set when the bold text holds a link. */
  | { kind: 'strong'; text: string; inline?: Inline[] }
  | { kind: 'link'; link: WikiLink }
  /** A web link: `[label](https://…)` or a bare `https://…`, only with `urls` on and a safe scheme. */
  | { kind: 'url'; text: string; href: string };

export interface ParseOptions {
  /** Read `[[name]]` in plain text as a link. Off for tool output, on for rule and skill text. */
  wikilinks?: boolean;
  /**
   * Read `[label](url)` and bare `https://…` addresses as web links. Only http, https and
   * mailto addresses become links; any other scheme (`javascript:`, `data:`) stays text.
   */
  urls?: boolean;
}

/** `href` when it is a web address a link may open: http, https or mailto. Else null. */
export function safeHref(href: string): string | null {
  const trimmed = href.trim();
  return /^(https?:\/\/[^\s<>"]+|mailto:[^\s<>"]+)$/i.test(trimmed) ? trimmed : null;
}

// `[label](url)` or a bare address. A bare address leaves trailing punctuation out.
const URL_PATTERN = /\[([^\]\n]+)\]\(([^()\s]+)\)|\b(https?:\/\/[^\s<>"'`]+[^\s<>"'`.,;:!?)\]])/g;

/** Plain text with its web links split out. */
function splitUrls(text: string): Inline[] {
  const parts: Inline[] = [];
  let last = 0;
  URL_PATTERN.lastIndex = 0;
  for (let match = URL_PATTERN.exec(text); match; match = URL_PATTERN.exec(text)) {
    const href = safeHref(match[2] ?? match[3] ?? '');
    if (href === null) continue;
    if (match.index > last) parts.push({ kind: 'text', text: text.slice(last, match.index) });
    parts.push({ kind: 'url', text: match[1] ?? href, href });
    last = URL_PATTERN.lastIndex;
  }
  if (last < text.length) parts.push({ kind: 'text', text: text.slice(last) });
  return parts;
}

export type Block =
  | { type: 'heading'; level: number; inline: Inline[] }
  | { type: 'code'; language: string; text: string }
  | { type: 'table'; header: Inline[][]; rows: Inline[][][] }
  | { type: 'list'; ordered: boolean; items: Inline[][] }
  | { type: 'text'; inline: Inline[] };

export function parseInline(source: string, options: ParseOptions = {}): Inline[] {
  const parts: Inline[] = [];
  const plain = (text: string) => {
    if (options.wikilinks) parts.push(...splitWikiLinks(text));
    else if (options.urls) parts.push(...splitUrls(text));
    else parts.push({ kind: 'text', text });
  };
  const pattern = /`([^`\n]+)`|\*\*([^*\n]+)\*\*/g;
  let last = 0;
  for (let match = pattern.exec(source); match; match = pattern.exec(source)) {
    if (match.index > last) plain(source.slice(last, match.index));
    if (match[1] !== undefined) parts.push({ kind: 'code', text: match[1] });
    else {
      const text = match[2] ?? '';
      // Bold text can hold a code span, which is never a link.
      const inner = options.wikilinks ? splitWikiLinks(text, true) : [];
      parts.push(inner.some((part) => part.kind === 'link') ? { kind: 'strong', text, inline: inner } : { kind: 'strong', text });
    }
    last = pattern.lastIndex;
  }
  if (last < source.length) plain(source.slice(last));
  return parts;
}

const HEADING = /^(#{1,6})\s+(.*)$/;
const FENCE = /^\s*```\s*([\w+-]*)\s*$/;
const BULLET = /^\s*[-*]\s+(.*)$/;
const ORDERED = /^\s*\d+[.)]\s+(.*)$/;
// "  12 | let x" or "12: let x": numbered source from the graph.
const NUMBERED = /^\s*\d+\s*[|│:]\s?/;
const RULE_CELL = /^:?-{3,}:?$/;

/** The line under a table header: cells of dashes, such as "|---|:---:|". */
function isTableRule(line: string): boolean {
  const trimmed = line.trim();
  if (!trimmed.includes('-')) return false;
  const inner = trimmed.replace(/^\|/, '').replace(/\|$/, '');
  return inner.split('|').every((cell) => RULE_CELL.test(cell.trim()));
}

/** A table row at its bars. With links on, the bar of `[[name|label]]` is not a cell border. */
function splitRow(row: string, options: ParseOptions): string[] {
  if (!options.wikilinks) return row.split('|');
  // Only a real link keeps its bar; brackets in a code span or without a target split as always.
  const out = [''];
  for (const part of splitWikiLinks(row, true)) {
    const pieces = part.kind === 'link' ? [part.link.text] : part.text.split('|');
    out[out.length - 1] += pieces[0] ?? '';
    out.push(...pieces.slice(1));
  }
  return out;
}

function cells(line: string, options: ParseOptions): Inline[][] {
  const trimmed = line.trim().replace(/^\|/, '').replace(/\|$/, '');
  return splitRow(trimmed, options).map((cell) => parseInline(cell.trim(), options));
}

/**
 * A fenced block that opens at line `i`: its language and where its text ends.
 * Tool output keeps three backticks; rule and skill text follows the server,
 * which also reads `~~~`, longer fences and any info string as a fence.
 */
function fenceAt(lines: readonly string[], i: number, options: ParseOptions): { language: string; body: string[]; next: number } | null {
  const line = lines[i] ?? '';
  const body: string[] = [];
  let next = i + 1;
  if (!options.wikilinks) {
    const fence = FENCE.exec(line);
    if (!fence) return null;
    while (next < lines.length && !FENCE.test(lines[next] ?? '')) body.push(lines[next++] ?? '');
    return { language: fence[1] ?? '', body, next: next + 1 };
  }
  const open = fenceMarker(line);
  if (!open) return null;
  const closes = (candidate: string) => {
    const marker = fenceMarker(candidate);
    return marker !== null && marker.char === open.char && marker.length >= open.length;
  };
  while (next < lines.length && !closes(lines[next] ?? '')) body.push(lines[next++] ?? '');
  const language = /^[\w+-]*/.exec(line.trim().slice(open.length).trim())?.[0] ?? '';
  return { language, body, next: next + 1 };
}

function isTableRow(line: string): boolean {
  return line.trim().startsWith('|') && line.trim().length > 1;
}

export function parseMarkdown(source: string, options: ParseOptions = {}): Block[] {
  const lines = source.replace(/\r\n?/g, '\n').split('\n');
  const blocks: Block[] = [];
  let text: string[] = [];
  const flush = () => {
    const body = text.join('\n').replace(/^\n+|\n+$/g, '');
    if (body) blocks.push({ type: 'text', inline: parseInline(body, options) });
    text = [];
  };
  let i = 0;
  while (i < lines.length) {
    const line = lines[i] ?? '';
    const fence = fenceAt(lines, i, options);
    if (fence) {
      flush();
      i = fence.next; // past the closing fence, or the end of an unterminated block
      blocks.push({ type: 'code', language: fence.language, text: fence.body.join('\n') });
      continue;
    }
    const heading = HEADING.exec(line);
    if (heading) {
      flush();
      blocks.push({ type: 'heading', level: (heading[1] ?? '#').length, inline: parseInline((heading[2] ?? '').trim(), options) });
      i += 1;
      continue;
    }
    if (isTableRow(line) && i + 1 < lines.length && isTableRule(lines[i + 1] ?? '')) {
      flush();
      const header = cells(line, options);
      const rows: Inline[][][] = [];
      i += 2;
      while (i < lines.length && isTableRow(lines[i] ?? '')) rows.push(cells(lines[i++] ?? '', options));
      blocks.push({ type: 'table', header, rows });
      continue;
    }
    if (NUMBERED.test(line) && i + 1 < lines.length && NUMBERED.test(lines[i + 1] ?? '')) {
      flush();
      const body: string[] = [];
      while (i < lines.length && NUMBERED.test(lines[i] ?? '')) body.push(lines[i++] ?? '');
      blocks.push({ type: 'code', language: 'source', text: body.join('\n') });
      continue;
    }
    const bullet = BULLET.exec(line);
    const ordered = bullet ? null : ORDERED.exec(line);
    if (bullet || ordered) {
      flush();
      const pattern = bullet ? BULLET : ORDERED;
      const items: Inline[][] = [];
      for (let item = pattern.exec(lines[i] ?? ''); item; item = pattern.exec(lines[i] ?? '')) {
        items.push(parseInline(item[1] ?? '', options));
        i += 1;
        if (i >= lines.length) break;
      }
      blocks.push({ type: 'list', ordered: !bullet, items });
      continue;
    }
    if (line.trim() === '') flush();
    else text.push(line);
    i += 1;
  }
  flush();
  return blocks;
}
