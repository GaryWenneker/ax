// The human text inside the envelopes clients and coordinators wrap around a message
// (`<relay>` with `<cited>` and `<note>`, `<wake>` with `<message>`, `<task-notification>`,
// `<agent-message>`, `<system-reminder>`, `<coordinator-relay>`, `<project_claude_message>`,
// slash-command tags, and the "continued from a previous conversation" preamble).
// Mirrors crates/ax-usage/src/envelope.rs, so a page shows clean text also for data
// an older ax stored raw. Every title, turn line and message preview reads through it.

export type EnvelopeKind = 'Coordinator' | 'Task update' | 'Agent report' | 'Continued' | 'Wake';

/** A `<cited>` message of a relay. */
export interface Cited {
  author: string;
  name: string | null;
  /** ISO time, when given. */
  at: string | null;
  text: string;
}

export interface Unwrapped {
  /** The human content; empty when the message holds none. */
  text: string;
  kind: EnvelopeKind | null;
  /** A relay's parts: the person's own messages, the coordinator's context, its note. */
  asks: Cited[];
  context: Cited[];
  note: string | null;
}

interface Element { head: string; inner: string }

function elements(text: string, tag: string): Element[] {
  const out: Element[] = [];
  const re = new RegExp(`<${tag}(?=[\\s>/])([^>]*)>`, 'g');
  let m: RegExpExecArray | null;
  while ((m = re.exec(text))) {
    const start = m.index + m[0].length;
    const close = text.indexOf(`</${tag}>`, start);
    out.push({ head: m[1] ?? '', inner: text.slice(start, close < 0 ? text.length : close) });
    re.lastIndex = close < 0 ? text.length : close + tag.length + 3;
  }
  return out;
}

const attr = (head: string, name: string): string | null => {
  const m = new RegExp(`\\b${name}="([^"]*)"`).exec(head);
  return m ? m[1]! : null;
};
const startsWithTag = (text: string, tag: string) => new RegExp(`^<${tag}(?=[\\s>])`).test(text);
const SPOKEN = new Set(['command-args', 'user-prompt', 'user_query', 'user-message']);

/** What the person wrote: client wrappers (any tag with `-` or `_`) dropped, slash-command lines skipped. */
export function spokenText(text: string): string {
  const dropped = text.replace(/<([a-zA-Z][\w-]*[-_][\w-]*)(?:\s[^>]*)?>([\s\S]*?)(?:<\/\1>|$)/g, (_all, name: string, inner: string) => (SPOKEN.has(name) ? `\n${inner}\n` : '\n'));
  return dropped.split('\n').map((l) => l.trim()).filter((l) => l && !(l.startsWith('/') && !l.includes(' ') && l.length < 40) && !l.startsWith('Caveat:')).join('\n');
}

const tidy = (text: string) => text.split('\n').map((l) => l.replace(/\s+/g, ' ').trim()).filter(Boolean).join('\n');
const withoutLeadingUrls = (text: string) => text.replace(/^(?:\s*<?https?:\/\/\S+?>?(?=\s|$))+/, '').trimStart();

function firstSentence(text: string): string {
  const line = text.split('\n').map((l) => l.trim()).find(Boolean) ?? '';
  const m = /^.*?[.!?](?=\s|$)/.exec(line);
  return m ? m[0] : line;
}

function continuedText(text: string): string {
  const lines = text.split('\n').map((l) => l.trim());
  const at = lines.findIndex((l) => l.includes('Primary Request and Intent'));
  if (at < 0) return '';
  const after = lines[at]!.split('Primary Request and Intent:')[1]?.trim() ?? '';
  const found = [after, ...lines.slice(at + 1)].map((l) => l.replace(/^[-* ]+/, '')).find((l) => l && !l.startsWith('<'));
  return found ? firstSentence(spokenText(found)) : '';
}

const cited = (e: Element): Cited => ({ author: attr(e.head, 'author') ?? '', name: attr(e.head, 'name'), at: attr(e.head, 'at'), text: tidy(spokenText(e.inner)) });

/** A message without its envelope: the human text, the envelope's kind, and a relay's parts. */
export function unwrapMessage(message: string): Unwrapped {
  let text = message.trim();
  for (const outer of ['project_claude_message', 'coordinator-relay']) {
    if (startsWithTag(text, outer)) text = (elements(text, outer)[0]?.inner ?? text).trim();
  }
  let body = text;
  let kind: EnvelopeKind | null = null;
  let asks: Cited[] = [];
  let context: Cited[] = [];
  let note: string | null = null;
  if (text.startsWith('This session is being continued')) {
    kind = 'Continued';
    body = continuedText(text);
  } else if (startsWithTag(text, 'task-notification')) {
    kind = 'Task update';
    body = (elements(text, 'summary')[0] ?? elements(text, 'status')[0])?.inner.trim() ?? '';
  } else if (startsWithTag(text, 'agent-message')) {
    kind = 'Agent report';
    body = firstSentence(spokenText(elements(text, 'agent-message')[0]?.inner ?? ''));
  } else if (startsWithTag(text, 'wake')) {
    kind = 'Wake';
    const messages = elements(text, 'message');
    const human = messages.filter((m) => attr(m.head, 'from') === 'human');
    body = (human.length ? human : messages).map((m) => m.inner).join('\n');
  } else if (startsWithTag(text, 'relay')) {
    kind = 'Coordinator';
    const all = elements(text, 'cited').map(cited);
    asks = all.filter((c) => c.author === 'user');
    context = all.filter((c) => c.author !== 'user');
    const n = elements(text, 'note')[0];
    note = n ? tidy(spokenText(n.inner)) || null : null;
    body = asks.length ? asks.map((c) => c.text).join('\n') : note ?? '';
  }
  return { text: tidy(withoutLeadingUrls(spokenText(body))), kind, asks, context, note };
}

/** `text` cut to `max` characters at a word, with `…` when cut. */
export function cutAtWord(text: string, max: number): string {
  if (text.length <= max) return text;
  const cut = text.slice(0, max);
  const space = cut.lastIndexOf(' ');
  return `${(space > max / 2 ? cut.slice(0, space) : cut).replace(/[\s,;:–-]+$/, '')}…`;
}

/** One clean line from a message, cut at a word; null when it holds no words of its own. */
export function cleanTitle(message: string, max = 120): string | null {
  const line = unwrapMessage(message).text.split('\n').find(Boolean);
  return line && !line.startsWith('<') ? cutAtWord(line, max) : null;
}

/** A clean line, else the envelope's name ("Task update message"), else the text as it was. */
export function readableLine(message: string, max = 160): string {
  if (!message) return '';
  const title = cleanTitle(message, max);
  if (title) return title;
  const kind = unwrapMessage(message).kind;
  return kind ? `${kind} message` : /^\s*</.test(message) ? '' : message;
}

/** Tags that must never reach a rendered title or turn line. */
export const WRAPPER_TAG = /<\/?(relay|cited|note|wake|message|task-notification|agent-message|system-reminder|coordinator-relay|project_claude_message|command-name|command-message|command-args)\b/;
