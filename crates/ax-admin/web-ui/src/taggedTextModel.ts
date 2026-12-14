// Text that mixes Markdown with XML-like tags, as ax answers a preflight:
// `<ax_policy note="…">` on its own line, Markdown, then `</ax_policy>`. The
// parser turns it into a tree: Markdown runs, tag blocks that hold their own
// tree, and lone tags (an opener that is never closed, a stray closer). Tags
// inside a code fence are text. Pure, so the tests run in node.

export interface TagAttr {
  name: string;
  /** Null for a bare attribute without `=`. */
  value: string | null;
  /** The quote the value was written with, or '' when unquoted. */
  quote: '"' | "'" | '';
}

export interface TagHead {
  name: string;
  attrs: TagAttr[];
  /** Written as `<name … />`. */
  selfClosing: boolean;
}

export type TaggedNode =
  | { kind: 'text'; text: string }
  | { kind: 'block'; tag: TagHead; children: TaggedNode[]; lines: number }
  | { kind: 'tag'; tag: TagHead; closing: boolean };

const NAME = /^[A-Za-z_][\w:.-]*/;

/**
 * The tag at the start of `source` (`<name attr="v" a=b>`), with where it ends,
 * or null when `source` does not open with a tag. Quoted values may hold `>`.
 */
export function readTag(source: string): { tag: TagHead; closing: boolean; end: number } | null {
  if (source[0] !== '<') return null;
  let i = 1;
  const closing = source[i] === '/';
  if (closing) i += 1;
  const name = NAME.exec(source.slice(i))?.[0];
  if (!name) return null;
  i += name.length;
  const attrs: TagAttr[] = [];
  for (;;) {
    const ws = /^\s*/.exec(source.slice(i))?.[0].length ?? 0;
    i += ws;
    if (source[i] === '>') return { tag: { name, attrs, selfClosing: false }, closing, end: i + 1 };
    if (source.startsWith('/>', i) && !closing) return { tag: { name, attrs, selfClosing: true }, closing, end: i + 2 };
    if (closing || ws === 0) return null;
    const attr = NAME.exec(source.slice(i))?.[0];
    if (!attr) return null;
    i += attr.length;
    if (source[i] !== '=') { attrs.push({ name: attr, value: null, quote: '' }); continue; }
    i += 1;
    const q = source[i];
    if (q === '"' || q === "'") {
      const close = source.indexOf(q, i + 1);
      if (close < 0) return null;
      attrs.push({ name: attr, value: source.slice(i + 1, close), quote: q });
      i = close + 1;
    } else {
      const value = /^[^\s>]+/.exec(source.slice(i))?.[0];
      if (!value) return null;
      // An unquoted value ends before `/>`.
      const trimmed = value.endsWith('/') && source[i + value.length] === '>' ? value.slice(0, -1) : value;
      attrs.push({ name: attr, value: trimmed, quote: '' });
      i += trimmed.length;
    }
  }
}

const FENCE = /^\s*(```|~~~)/;

interface Open { tag: TagHead; children: TaggedNode[]; lines: number }

/** The tree of a text that mixes Markdown with tag lines. */
export function parseTagged(source: string): TaggedNode[] {
  const lines = source.replace(/\r\n?/g, '\n').split('\n');
  const root: TaggedNode[] = [];
  const stack: Open[] = [];
  let buffer: string[] = [];
  let fence: string | null = null;
  const into = (): TaggedNode[] => stack[stack.length - 1]?.children ?? root;
  const flush = () => {
    const text = buffer.join('\n');
    buffer = [];
    if (text.trim()) into().push({ kind: 'text', text });
  };
  const countLine = () => { for (const open of stack) open.lines += 1; };
  // Close the innermost open block named `name`; blocks opened inside it and never closed lose their frame.
  const close = (name: string): boolean => {
    const at = stack.map((o) => o.tag.name).lastIndexOf(name);
    if (at < 0) return false;
    flush();
    while (stack.length > at + 1) unframe(stack.pop()!);
    const open = stack.pop()!;
    into().push({ kind: 'block', tag: open.tag, children: open.children, lines: open.lines });
    return true;
  };
  const unframe = (open: Open) => {
    const parent = into();
    parent.push({ kind: 'tag', tag: open.tag, closing: false }, ...open.children);
  };
  for (const line of lines) {
    if (fence !== null) {
      buffer.push(line);
      countLine();
      if (FENCE.exec(line)?.[1] === fence) fence = null;
      continue;
    }
    const fenceOpen = FENCE.exec(line);
    if (fenceOpen) {
      fence = fenceOpen[1]!;
      buffer.push(line);
      countLine();
      continue;
    }
    const trimmed = line.trim();
    const read = trimmed.startsWith('<') ? readTag(trimmed) : null;
    if (!read) {
      // Text that ends a block on the same line: `…so far.</ax_note>`.
      const tail = /<\/([A-Za-z_][\w:.-]*)\s*>\s*$/.exec(line);
      if (tail && stack.some((o) => o.tag.name === tail[1])) {
        const before = line.slice(0, tail.index);
        if (before.trim()) { buffer.push(before); countLine(); }
        close(tail[1]!);
        continue;
      }
      buffer.push(line);
      countLine();
      continue;
    }
    const rest = trimmed.slice(read.end);
    if (read.closing) {
      if (!close(read.tag.name)) { flush(); into().push({ kind: 'tag', tag: read.tag, closing: true }); }
      if (rest.trim()) { buffer.push(rest); countLine(); }
      continue;
    }
    flush();
    if (read.tag.selfClosing) {
      into().push({ kind: 'tag', tag: read.tag, closing: false });
      if (rest.trim()) { buffer.push(rest); countLine(); }
      continue;
    }
    const closer = `</${read.tag.name}>`;
    if (rest.trimEnd().endsWith(closer)) {
      // A whole block on one line: `<ax_chat session=…>Pass this id…</ax_chat>`.
      const inner = rest.trimEnd().slice(0, -closer.length);
      into().push({ kind: 'block', tag: read.tag, children: inner.trim() ? [{ kind: 'text', text: inner }] : [], lines: inner.trim() ? 1 : 0 });
      continue;
    }
    stack.push({ tag: read.tag, children: [], lines: 0 });
    if (rest.trim()) { buffer.push(rest); countLine(); }
  }
  flush();
  while (stack.length > 0) unframe(stack.pop()!);
  return root;
}

/** True when the text holds at least one tag line outside a code fence, so it is worth showing as tagged text. */
export function hasTagLines(source: string): boolean {
  if (!/^\s*<\/?[A-Za-z_]/m.test(source)) return false;
  // The outermost tags sit at the top of the tree.
  return parseTagged(source).some((node) => node.kind !== 'text');
}

/** The parts of a tag to colour, with highlight.js class names (see `.hl` in admin.css). */
export function tagPieces(tag: TagHead, closing = false): { text: string; cls: string }[] {
  const pieces: { text: string; cls: string }[] = [{ text: closing ? '</' : '<', cls: 'hljs-punctuation' }, { text: tag.name, cls: 'hljs-name' }];
  if (!closing) {
    for (const a of tag.attrs) {
      pieces.push({ text: ' ', cls: '' }, { text: a.name, cls: 'hljs-attr' });
      if (a.value !== null) pieces.push({ text: '=', cls: 'hljs-punctuation' }, { text: `${a.quote}${a.value}${a.quote}`, cls: 'hljs-string' });
    }
  }
  pieces.push({ text: tag.selfClosing && !closing ? ' />' : '>', cls: 'hljs-punctuation' });
  return pieces;
}

/** Blocks with at least this many lines can be folded. */
export const FOLD_LINES = 4;

// ---------- A clean title for text that is a client wrapper ----------

const WRAPPER_TITLES: Readonly<Record<string, (attrs: ReadonlyMap<string, string>) => string>> = {
  project_claude_message: () => 'Message from the project coordinator',
  relay: (a) => (a.get('from') ? `Relayed message from the ${a.get('from')}` : 'Relayed message'),
  'task-notification': () => 'Background task finished',
  'agent-message': () => 'Report from a subagent',
  'system-reminder': () => 'System reminder',
  'local-command-stdout': () => 'Output of a local command',
  'command-message': () => 'Command',
  'user-prompt-submit-hook': () => 'Prompt hook output',
};

function oneLine(text: string, max: number): string {
  const line = text.replace(/\s+/g, ' ').trim();
  return line.length > max ? `${line.slice(0, max - 1).trimEnd()}…` : line;
}

function humanName(name: string): string {
  const words = name.replace(/[_-]+/g, ' ').trim();
  return words ? `${words[0]!.toUpperCase()}${words.slice(1)}` : 'Message';
}

/**
 * A title written as markup (`<relay from="coordinator" session="…">`, or cut
 * off in the middle of a tag) made readable: a known wrapper gets its own name,
 * `<command-name>/x</command-name>` reads "Command /x", any other tag its name
 * in words. `session` is the session the tag names, if any. Null when the text
 * does not start with a tag.
 */
export function cleanMarkupTitle(text: string, max = 90): { title: string; session: string | null } | null {
  const body = text.trim();
  if (!/^<[A-Za-z_]/.test(body)) return null;
  // A title cut off inside its first tag still names the tag and maybe some attributes.
  const read = readTag(body) ?? readTag(`${body.replace(/…$/, '').replace(/="[^"]*$/, '')}>`) ?? readTag(`${(/^<[A-Za-z_][\w:.-]*/.exec(body) ?? ['<x'])[0]}>`);
  if (!read) return null;
  const attrs = new Map(read.tag.attrs.map((a) => [a.name, a.value ?? '']));
  const session = attrs.get('session') || null;
  const command = /<command-name>\s*([^<]+?)\s*<\/command-name>/.exec(body);
  if (command) return { title: oneLine(`Command ${command[1]}`, max), session };
  const named = WRAPPER_TITLES[read.tag.name];
  if (named) return { title: named(attrs), session };
  // Text after the tags is the real title.
  const after = body.replace(/<[^<>]*>?/g, ' ').trim();
  if (after.length >= 3) return { title: oneLine(after, max), session };
  return { title: humanName(read.tag.name), session };
}
