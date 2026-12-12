// The answer chat without React: the messages of one page's conversation with
// ax's answer model, the earlier turns sent along with a follow-up, reactions,
// edit & resend, regenerate, delete, and keeping it in sessionStorage. Pure, so
// it is tested with node.

import type { KeyValueStore } from './emojiModel.ts';

export type ChatRole = 'user' | 'assistant';
export type ChatState = 'pending' | 'streaming' | 'done' | 'failed' | 'stopped';

/** One reaction on a message: ax's own (the model's), Gary's, or both. */
export interface ChatReaction {
  emoji: string;
  /** Chosen by ax's answer model. */
  ax: boolean;
  /** Added by the person using AX Admin. */
  mine: boolean;
}

export interface ChatMessage {
  id: string;
  role: ChatRole;
  /** Markdown for the model, plain text for the person. */
  text: string;
  /** Milliseconds since the epoch. */
  at: number;
  reactions: ChatReaction[];
  /** Assistant: where its answer is. User messages are always `done`. */
  state: ChatState;
  /** Assistant: the question it answers. */
  replyTo?: string;
  /** Assistant: written by the page itself (no model on), not by the model. */
  byPage?: boolean;
  /** Assistant, by the page: the model was asked but gave no usable answer, so the page answered. */
  fellBack?: boolean;
  /** Assistant, by the page: the model's short summary on top, as far as it passed the grounding check. */
  summary?: string;
  /** Assistant, by the page: a view of its own instead of the text, e.g. "ask" (Ask ax's routed answer). */
  view?: string;
  /** Assistant, by the page: where the model's summary is. */
  summaryState?: 'pending' | 'streaming' | 'done' | 'failed';
  /** Assistant, by a model: who wrote it ("Claude CLI", "ax's local model"). */
  by?: string;
  /** Assistant: tokens per second when it was written. */
  tokensPerSec?: number;
  /** User: changed and sent again. */
  edited?: boolean;
  /** Assistant, by the page: the period this answer is about, when it moved the chat to another one. */
  period?: ChatPeriod;
}

/** A period a chat is about: its chip label and its days (null for all time). */
export interface ChatPeriod { label: string; since: string | null; until: string | null }

/**
 * The period the chat is about after its latest answers: the last answer that named one,
 * else none (the page's own period). One source of truth for the composer chip and follow-ups.
 */
export function chatPeriod(chat: Chat, before?: string): ChatPeriod | null {
  const end = before ? chat.messages.findIndex((m) => m.id === before) : chat.messages.length;
  for (let i = (end < 0 ? chat.messages.length : end) - 1; i >= 0; i--) {
    const m = chat.messages[i]!;
    if (m.role === 'assistant' && m.period) return m.period;
  }
  return null;
}

export interface Chat {
  /** The first question, from the page's search box. */
  seed: string;
  messages: ChatMessage[];
}

/** A turn as the answer model reads it. */
export interface ContextTurn {
  role: ChatRole;
  text: string;
}

/** How many earlier messages go along with a follow-up, and how long each may be. */
export const CONTEXT_TURNS = 6;
export const CONTEXT_CHARS = 1200;

const STORAGE_PREFIX = 'ax-admin.chat.';

let counter = 0;
/** A message id unique within this page. */
export function newId(now: number = Date.now()): string {
  counter += 1;
  return `m${now.toString(36)}${counter.toString(36)}${Math.floor(Math.random() * 1e6).toString(36)}`;
}

/** An empty chat; with a seed question, the chat starts from it. */
export function emptyChat(seed = ''): Chat {
  return { seed, messages: [] };
}

/** Adds the person's question and an assistant message waiting for its answer. Returns the chat and the assistant id. */
export function ask(chat: Chat, text: string, now: number = Date.now(), ids: { user?: string; reply?: string } = {}): { chat: Chat; replyId: string; questionId: string } {
  const questionId = ids.user ?? newId(now);
  const replyId = ids.reply ?? newId(now);
  const question: ChatMessage = { id: questionId, role: 'user', text: text.trim(), at: now, reactions: [], state: 'done' };
  const reply: ChatMessage = { id: replyId, role: 'assistant', text: '', at: now, reactions: [], state: 'pending', replyTo: questionId };
  return { chat: { ...chat, seed: chat.seed || text.trim(), messages: [...chat.messages, question, reply] }, replyId, questionId };
}

/** Changes one message. */
export function update(chat: Chat, id: string, patch: Partial<Omit<ChatMessage, 'id' | 'role'>>): Chat {
  return { ...chat, messages: chat.messages.map((m) => (m.id === id ? { ...m, ...patch } : m)) };
}

/** ax's only reaction of its own: 👀 on a question while a slow answer is being looked up. */
export const LOOKING = '👀';

/** A question waits long for its answer: ax marks it with 👀 (never a decorative emoji). */
export function markLooking(chat: Chat, replyId: string): Chat {
  const q = questionOf(chat, replyId);
  const reply = chat.messages.find((m) => m.id === replyId);
  if (!q || !reply || (reply.state !== 'pending' && !(reply.state === 'streaming' && !reply.text))) return chat;
  return setAxReaction(chat, q.id, LOOKING);
}

/**
 * An answer arrives (or ends): it is changed with `patch`, and ax's 👀 on its question
 * goes away. A normal question and answer leave no reaction of ax; the person's stay.
 */
export function settleReply(chat: Chat, replyId: string, patch: Partial<Omit<ChatMessage, 'id' | 'role'>>): Chat {
  const next = update(chat, replyId, patch);
  const q = questionOf(next, replyId);
  return q && q.reactions.some((r) => r.ax) ? setAxReaction(next, q.id, null) : next;
}

/** Sets ax's reaction on a message (the model's emoji on the question), replacing an earlier one of ax. */
export function setAxReaction(chat: Chat, id: string, emoji: string | null): Chat {
  return {
    ...chat,
    messages: chat.messages.map((m) => {
      if (m.id !== id) return m;
      const kept = m.reactions.map((r) => (r.ax ? { ...r, ax: false } : r)).filter((r) => r.ax || r.mine);
      if (!emoji) return { ...m, reactions: kept };
      const at = kept.findIndex((r) => r.emoji === emoji);
      const reactions = at >= 0 ? kept.map((r, i) => (i === at ? { ...r, ax: true } : r)) : [{ emoji, ax: true, mine: false }, ...kept];
      return { ...m, reactions };
    }),
  };
}

/** Adds the person's reaction, or takes it away when it is there. */
export function toggleReaction(chat: Chat, id: string, emoji: string): Chat {
  return {
    ...chat,
    messages: chat.messages.map((m) => {
      if (m.id !== id) return m;
      const at = m.reactions.findIndex((r) => r.emoji === emoji);
      if (at < 0) return { ...m, reactions: [...m.reactions, { emoji, ax: false, mine: true }] };
      const reactions = m.reactions
        .map((r, i) => (i === at ? { ...r, mine: !r.mine } : r))
        .filter((r) => r.ax || r.mine);
      return { ...m, reactions };
    }),
  };
}

/** How many reacted with it: ax and the person count one each. */
export function reactionCount(r: ChatReaction): number {
  return (r.ax ? 1 : 0) + (r.mine ? 1 : 0);
}

const clip = (s: string, max: number) => (s.length > max ? `${s.slice(0, max - 1).trimEnd()}…` : s);

/**
 * The earlier turns sent with the question `replyId` answers: the finished messages
 * before that question, at most CONTEXT_TURNS, each clipped. Failed or empty answers
 * are left out.
 */
export function contextFor(chat: Chat, replyId: string, max = CONTEXT_TURNS, chars = CONTEXT_CHARS): ContextTurn[] {
  const reply = chat.messages.find((m) => m.id === replyId);
  const end = reply?.replyTo ? chat.messages.findIndex((m) => m.id === reply.replyTo) : chat.messages.findIndex((m) => m.id === replyId);
  const before = (end >= 0 ? chat.messages.slice(0, end) : chat.messages)
    .filter((m) => m.text.trim() !== '' && (m.role === 'user' || m.state === 'done' || m.state === 'stopped'));
  return before.slice(-max).map((m) => ({ role: m.role, text: clip(m.text.trim(), chars) }));
}

/** The question an assistant message answers. */
export function questionOf(chat: Chat, replyId: string): ChatMessage | null {
  const reply = chat.messages.find((m) => m.id === replyId);
  return (reply?.replyTo && chat.messages.find((m) => m.id === reply.replyTo)) || null;
}

/**
 * Edit & resend: the question gets the new text and everything after it goes;
 * a new assistant message waits for the answer. `null` when it is no question.
 */
export function editAndResend(chat: Chat, questionId: string, text: string, now: number = Date.now(), replyId: string = newId(now)): { chat: Chat; replyId: string } | null {
  const at = chat.messages.findIndex((m) => m.id === questionId && m.role === 'user');
  const clean = text.trim();
  if (at < 0 || !clean) return null;
  const question = { ...chat.messages[at]!, text: clean, edited: true, at: now };
  const reply: ChatMessage = { id: replyId, role: 'assistant', text: '', at: now, reactions: [], state: 'pending', replyTo: questionId };
  const messages = [...chat.messages.slice(0, at), question, reply];
  return { chat: { ...chat, seed: at === 0 ? clean : chat.seed, messages }, replyId };
}

/**
 * Regenerate: the answer and everything after it go; a new assistant message
 * waits for a new answer to the same question. `null` when it is no answer.
 */
export function regenerate(chat: Chat, replyId: string, now: number = Date.now(), nextId: string = newId(now)): { chat: Chat; replyId: string } | null {
  const at = chat.messages.findIndex((m) => m.id === replyId && m.role === 'assistant');
  const reply = chat.messages[at];
  if (at < 0 || !reply?.replyTo) return null;
  const fresh: ChatMessage = { id: nextId, role: 'assistant', text: '', at: now, reactions: [], state: 'pending', replyTo: reply.replyTo };
  return { chat: { ...chat, messages: [...chat.messages.slice(0, at), fresh] }, replyId: nextId };
}

/** Takes a message out of this chat. A question takes its answers along. */
export function remove(chat: Chat, id: string): Chat {
  const gone = new Set([id]);
  for (const m of chat.messages) if (m.replyTo && gone.has(m.replyTo)) gone.add(m.id);
  const messages = chat.messages.filter((m) => !gone.has(m.id));
  return { ...chat, seed: messages.length === 0 ? '' : chat.seed, messages };
}

/** The message as a Markdown quote, for the composer: "> line" per line and a blank line. */
export function quote(message: ChatMessage, max = 600): string {
  const body = clip(message.text.trim(), max);
  return `${body.split('\n').map((l) => `> ${l}`.trimEnd()).join('\n')}\n\n`;
}

/** The message as Markdown, with who wrote it. */
export function asMarkdown(message: ChatMessage, locale: string): string {
  const when = new Date(message.at).toLocaleString(locale, { dateStyle: 'medium', timeStyle: 'short' });
  return `**${message.role === 'user' ? 'You' : 'ax'}** · ${when}\n\n${message.text.trim()}\n`;
}

/** The latest assistant message that is still being written. */
export function busy(chat: Chat): ChatMessage | null {
  const writing = (s: string | undefined) => s === 'pending' || s === 'streaming';
  return chat.messages.find((m) => m.role === 'assistant' && (writing(m.state) || writing(m.summaryState))) ?? null;
}

/** A message from before a reload that was still being written cannot go on: it is stopped. */
function settle(m: ChatMessage): ChatMessage {
  return m.state === 'pending' || m.state === 'streaming' ? { ...m, state: m.text ? 'stopped' : 'failed' } : m;
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);

function readMessage(v: unknown): ChatMessage | null {
  if (!isRecord(v) || typeof v.id !== 'string' || (v.role !== 'user' && v.role !== 'assistant') || typeof v.text !== 'string') return null;
  const states: ChatState[] = ['pending', 'streaming', 'done', 'failed', 'stopped'];
  const reactions = Array.isArray(v.reactions)
    ? v.reactions.filter(isRecord).filter((r) => typeof r.emoji === 'string' && (r.ax === true || r.mine === true)).map((r) => ({ emoji: r.emoji as string, ax: r.ax === true, mine: r.mine === true }))
    : [];
  const m: ChatMessage = {
    id: v.id, role: v.role, text: v.text,
    at: typeof v.at === 'number' ? v.at : 0,
    reactions,
    state: states.includes(v.state as ChatState) ? (v.state as ChatState) : 'done',
  };
  if (typeof v.replyTo === 'string') m.replyTo = v.replyTo;
  if (v.byPage === true) m.byPage = true;
  if (v.fellBack === true) m.fellBack = true;
  if (typeof v.view === 'string') m.view = v.view;
  if (typeof v.summary === 'string') m.summary = v.summary;
  if (v.summaryState === 'done' || v.summaryState === 'failed') m.summaryState = v.summaryState;
  else if (v.summaryState === 'pending' || v.summaryState === 'streaming') m.summaryState = typeof v.summary === 'string' && v.summary ? 'done' : 'failed';
  if (typeof v.tokensPerSec === 'number') m.tokensPerSec = v.tokensPerSec;
  if (v.edited === true) m.edited = true;
  return m;
}

/** The chat of one page (`key`, e.g. "history"), from sessionStorage; an empty chat when none. */
export function loadChat(store: KeyValueStore | null, key: string): Chat {
  try {
    const raw = store?.getItem(STORAGE_PREFIX + key);
    const v = raw ? (JSON.parse(raw) as unknown) : null;
    if (isRecord(v) && Array.isArray(v.messages)) {
      const messages = v.messages.map(readMessage).filter((m): m is ChatMessage => m !== null).map(settle);
      return { seed: typeof v.seed === 'string' ? v.seed : '', messages };
    }
  } catch {
    // Unreadable: a new chat.
  }
  return emptyChat();
}

/** Keeps the chat for this browser tab; an empty chat is removed. */
export function saveChat(store: KeyValueStore | null, key: string, chat: Chat): void {
  try {
    if (chat.messages.length === 0 && !chat.seed) store?.removeItem(STORAGE_PREFIX + key);
    else store?.setItem(STORAGE_PREFIX + key, JSON.stringify(chat));
  } catch {
    // Full or blocked: the chat lives on in the page only.
  }
}

const QUESTION_WORDS = /^(what|when|where|which|who|whom|whose|why|how|did|do|does|is|are|was|were|can|could|should|would|will|has|have|had|show|tell|find|list|explain|summari[sz]e|wat|wanneer|waar|welke|wie|waarom|hoe|heb|hebben|had|was|waren|is|zijn|kan|kun|kunnen|moet|zou|wordt|toon|laat|vind|zoek|geef|leg)\b/i;

/** Free text that reads as a question to ax: a question mark, or several words starting with a question word. */
export function looksLikeQuestion(text: string): boolean {
  const t = text.trim();
  if (t.length < 3) return false;
  if (t.endsWith('?')) return true;
  const words = t.split(/\s+/).length;
  return words >= 3 && QUESTION_WORDS.test(t);
}

/** The URL parameter that carries a question from the command palette to the History page. */
export const ASK_PARAM = 'ask';

/**
 * Where the command palette puts "Ask ax: <text>": at the top when the text reads
 * as a question or no title matches it well (a title holding its first word), else
 * last. `null` for no text.
 */
export function askPlacement(query: string, titles: readonly string[]): 'top' | 'bottom' | null {
  const q = query.trim();
  if (!q) return null;
  if (looksLikeQuestion(q)) return 'top';
  const first = q.toLowerCase().split(/\s+/)[0] ?? '';
  const good = titles.some((t) => t.toLowerCase().split(/\s+/).some((w) => w.startsWith(first)));
  return good ? 'bottom' : 'top';
}
