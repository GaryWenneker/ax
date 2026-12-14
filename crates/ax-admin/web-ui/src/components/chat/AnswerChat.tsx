import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type FormEvent, type KeyboardEvent, type ReactNode } from 'react';
import { useActiveConnection } from '../../activeConnection';
import { callTool } from '../../api';
import { parsePoll, parseStart, prettyFences } from '../../answerModel';
import { UI_LOCALE } from '../../locale';
import { useToast } from '../../store/hooks';
import AxMark from '../../ui/AxMark';
import Icon from '../../ui/Icon';
import Thinking from '../../ui/Thinking';
import Typewriter from '../../ui/Typewriter';
import Markdown from '../Markdown';
import { ANSWER_TOOL, answerStatus } from '../ModelAnswer';
import ScopePicker from './ScopePicker';
import { composerWheel } from './wheelModel';
import { addScope, KIND_ICON, KIND_LABEL, removeScope, scopeOptions, slashAt, withoutSlash, type Scope, type ScopeCatalog, type ScopeOption } from './scopeModel';
import {
  ask, asMarkdown, busy, contextFor, editAndResend, emptyChat, loadChat, questionOf, quote, reactionCount, regenerate, remove, saveChat,
  chatPeriod, markLooking, settleReply, toggleReaction, update, type Chat, type ChatMessage, type ChatPeriod, type ContextTurn,
} from './chatModel';
import EmojiPicker from './EmojiPicker';
import MessageActions from './MessageActions';
import '../../styles/chat.css';
import WritingMark from '../../ui/WritingMark';

const POLL_MS = 150;
/** A model answer with no text after this long counts as failed, so the page's own answer shows. */
const SILENT_MS = 90_000;
/** A question waits this long before ax marks it 👀 (looking it up). */
const LOOKING_AFTER_MS = 4_000;

/** An answer ax writes itself; `view` names a view of the page's own instead of the text. */
export interface ScopeControl {
  chosen: readonly Scope[];
  implicit: Scope | null;
  catalog: ScopeCatalog;
  /** Agents, folders and sessions are still loading. */
  loading: boolean;
  onChange: (scopes: Scope[]) => void;
  /** The picker opened: a moment to load the lists once. */
  onOpen?: () => void;
}

export interface OwnAnswer { text: string; reaction: string | null; view?: string; /** The period the answer moved the chat to. */ period?: ChatPeriod }

export interface AnswerChatProps {
  /** Which page's chat this is, e.g. "history": it is kept per page for this browser tab. */
  chatKey: string;
  /** The first question, from the page's search box; a new one starts a new chat. */
  seed: string;
  /** What the page found for the seed is there, so the model can be asked. */
  ready: boolean;
  /** The `ax_answer` arguments (action included) for a question and its earlier turns. */
  requestFor: (question: string, conversation: ContextTurn[]) => Record<string, unknown> | Promise<Record<string, unknown>>;
  /** The page answers the first question itself even with a model on (facts ax works out: time spent, files changed). */
  pageFirst?: boolean;
  /** The page's own answer to the first question: when no model is on, and when the model gives no usable answer. */
  fallback?: { text: string; reaction: string | null } | null;
  /**
   * The page's own answer to a follow-up, when it has one (the same period asked again);
   * used when the model is off or gives no usable answer. Defaults to `fallback` for the first question only.
   */
  fallbackFor?: ((question: string, first: boolean) => { text: string; reaction: string | null } | null) | undefined;
  /**
   * ax's own answer to a question, before any model: a follow-up that asks for the
   * earlier answer in another layout (a table, a list per day) is laid out by the page.
   */
  ownAnswer?: ((question: string, first: boolean, period: ChatPeriod | null) => OwnAnswer | null | Promise<OwnAnswer | null>) | undefined;
  /**
   * What the question is about (a period, filters, the top results): shown as chips
   * at the top of the composer, like attachments on a message.
   */
  scope?: readonly string[] | undefined;
  /** The first scope chip is the period: it follows the period the chat's answers moved to. */
  periodChip?: boolean;
  /**
   * Scopes you choose for the next questions (period, source, folder, agent, session, file):
   * chips with a remove button, and "/" in the composer opens a picker. `implicit` is the
   * question's own period, shown dashed until you set one.
   */
  scopes?: ScopeControl | undefined;
  /** With `pageFirst`: the model also writes a short summary on top of the page's answer (grounded; dropped when it fails). */
  summarize?: boolean;
  /**
   * ax's grounding check over a model answer (model-answers-grounded): what may be
   * shown and copied of it, given the same evidence the model got. Every answer in
   * the chat goes through it: the first, follow-ups, regenerated and resent ones.
   */
  ground?: ((modelText: string, done: boolean, question?: string) => string) | undefined;
  /** A richer view of an answer (citations, sources); `null` shows its Markdown. */
  renderAnswer?: ((message: ChatMessage, first: boolean, shown: string, question: string) => ReactNode | null) | undefined;
  title?: string;
  /** What the model answers from, after "Answers by ax's local model", e.g. "over the top results". */
  about?: string;
  placeholder?: string;
  /** New chat was pressed: the page drops what it keeps about the chat (such as the period it moved to). */
  onNewChat?: (() => void) | undefined;
}

function sessionStore() {
  try { return window.sessionStorage; } catch { return null; }
}

const timeOf = (ms: number) => new Date(ms).toLocaleTimeString(UI_LOCALE, { hour: '2-digit', minute: '2-digit' });
const fullTime = (ms: number) => new Date(ms).toLocaleString(UI_LOCALE, { dateStyle: 'full', timeStyle: 'short' });

/** The model's short summary on top of the page's own answer, as far as it passed the grounding check. */
function Summary({ message, ground, backend }: { message: ChatMessage; ground: ((t: string, done: boolean) => string) | undefined; backend: string }) {
  const st = message.summaryState;
  if (!st) return null;
  if (st === 'pending') return <div className="chat-summary chat-summary--wait"><Thinking label={`${backend} is summing up`} /></div>;
  const text = message.summary ?? '';
  const shown = ground ? ground(text, st !== 'streaming') : text;
  // Nothing has passed the check yet: still summing up, not an empty caret.
  if (st === 'streaming' && !shown.trim()) return <div className="chat-summary chat-summary--wait"><Thinking label={`${backend} is summing up`} /></div>;
  if (st === 'failed' || (st === 'done' && !shown.trim())) return <p className="chat-fellback" data-testid="chat-summary-none"><Icon name="info" /> No summary from {backend} this time; below is what ax found.</p>;
  return (
    <div className="chat-summary" data-testid="chat-summary">
      <AnswerText message={{ ...message, byPage: false, state: st === 'streaming' ? 'streaming' : 'done' }} shown={shown} />
    </div>
  );
}

/** The person's text: quoted lines ("> …") as a quote, the rest as written. */
function UserText({ text }: { text: string }) {
  const lines = text.split('\n');
  const quoted: string[] = [];
  let i = 0;
  while (i < lines.length && /^>\s?/.test(lines[i] ?? '')) { quoted.push((lines[i] ?? '').replace(/^>\s?/, '')); i += 1; }
  const rest = lines.slice(i).join('\n').trim();
  return (
    <>
      {quoted.length > 0 && <blockquote className="chat-quote">{quoted.join('\n').trim()}</blockquote>}
      {rest && <p className="chat-user-text">{rest}</p>}
    </>
  );
}

/** A model answer: its Markdown with coloured code, a caret while it is written. */
export function AnswerText({ message, shown }: { message: ChatMessage; shown: string }) {
  const text = useMemo(() => prettyFences(shown), [shown]);
  const live = message.state === 'streaming';
  // A page-written answer types itself out once, when it is new.
  // Markdown with structure (a table, a list, links) shows as Markdown at once.
  const [fresh] = useState(() => message.byPage === true && Date.now() - message.at < 3_000 && !/^\s*(\||- |\d+\. )|\]\(https?:/m.test(message.text));
  if (fresh) return <Typewriter paragraphs={message.text.split(/\n{2,}/).map((p) => p.trim()).filter(Boolean)} />;
  return (
    <div className="model-answer" aria-busy={live} data-done={!live} data-testid="model-answer">
      <Markdown text={text} urls />
      {live && <WritingMark />}
    </div>
  );
}

/**
 * Its open `<details>` (sources lists) start folded: a follow-up repeats the sources of
 * the first answer, which then stay one click away instead of filling the thread.
 */
export function Folded({ children }: { children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const [done, setDone] = useState(false);
  useLayoutEffect(() => {
    if (done || !box.current) return;
    const open = box.current.querySelectorAll('details[open]');
    open.forEach((d) => d.removeAttribute('open'));
    if (open.length > 0) setDone(true);
  });
  return <div ref={box} className="chat-folded">{children}</div>;
}

interface OptionItem { id: string; icon: string; label: string; run: () => void; disabled: boolean }

/** The composer's "+" menu: arrow keys move, Enter or a click runs, Escape closes. */
function ChatOptions({ items, onClose }: { items: OptionItem[]; onClose: () => void }) {
  const list = useRef<HTMLUListElement>(null);
  useEffect(() => {
    list.current?.querySelector<HTMLElement>('button:not(:disabled)')?.focus();
    const down = (e: MouseEvent) => { if (list.current && !list.current.parentElement?.contains(e.target as Node)) onClose(); };
    document.addEventListener('mousedown', down);
    return () => document.removeEventListener('mousedown', down);
  }, [onClose]);
  const onKey = (e: KeyboardEvent<HTMLUListElement>) => {
    const buttons = [...(list.current?.querySelectorAll<HTMLButtonElement>('button:not(:disabled)') ?? [])];
    const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === 'ArrowDown') { e.preventDefault(); buttons[(at + 1) % buttons.length]?.focus(); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); buttons[(at - 1 + buttons.length) % buttons.length]?.focus(); }
    else if (e.key === 'Escape' || e.key === 'Tab') { e.preventDefault(); onClose(); (list.current?.previousElementSibling as HTMLElement | null)?.focus(); }
  };
  return (
    <ul ref={list} className="chat-menu chat-options" role="menu" aria-label="Chat options" onKeyDown={onKey} data-testid="chat-options-menu">
      {/* fixed-list: the composer's three options */}
      {items.map((item) => (
        <li key={item.id} role="none">
          <button type="button" role="menuitem" className="chat-menu-item" disabled={item.disabled} onClick={() => { onClose(); item.run(); }}>
            <Icon name={item.icon} /> {item.label}
          </button>
        </li>
      ))}
    </ul>
  );
}

/**
 * A chat with ax's answer model about what the page found: the person's questions
 * on the right, the answers on the left, each with reactions and a hover bar. The
 * first question comes from the page's search box; follow-ups from the composer
 * carry the earlier turns. Kept per page in sessionStorage; New chat clears it.
 */
export default function AnswerChat({ chatKey, seed, ready, requestFor, pageFirst = false, fallback = null, fallbackFor, ownAnswer, summarize = false, ground, renderAnswer, scope = [], periodChip = false, title = 'Chat with ax', about = '', placeholder = 'Ask a follow-up question…', onNewChat, scopes }: AnswerChatProps) {
  const { id: connectionId } = useActiveConnection();
  const toast = useToast();
  const [chat, setChat] = useState<Chat>(() => loadChat(sessionStore(), chatKey));
  const chatRef = useRef(chat);
  const [modelOn, setModelOn] = useState<boolean | null>(null);
  const [modelName, setModelName] = useState<string | null>(null);
  // The selected answer backend in words ("Claude CLI", "ax's local model"), for the header and pending lines.
  const [backend, setBackend] = useState<string | null>(null);
  const [options, setOptions] = useState(false);
  const [draft, setDraft] = useState('');
  const [editing, setEditing] = useState<string | null>(null);
  const [picker, setPicker] = useState<{ id: string; anchor: HTMLElement } | null>(null);
  const [atBottom, setAtBottom] = useState(true);
  const thread = useRef<HTMLDivElement>(null);
  const pin = useRef<string | null>(null);
  const placed = useRef(0);
  const composer = useRef<HTMLTextAreaElement>(null);
  const composerForm = useRef<HTMLFormElement>(null);
  // When the composer sticks to the bottom of the window over the thread, the thread's end gets
  // that much room below it, so its last lines are never hidden behind the composer.
  useEffect(() => {
    const t = thread.current;
    const f = composerForm.current;
    if (!t || !f) return;
    const fit = () => {
      const fr = f.getBoundingClientRect();
      const over = Math.min(fr.height + 16, Math.max(0, t.getBoundingClientRect().bottom - fr.top));
      const next = `${Math.ceil(over)}px`;
      if (t.style.getPropertyValue('--composer-over') === next) return;
      t.style.setProperty('--composer-over', next);
      // The room below changed: a chat that follows its end stays at it.
      if (stuck.current) { t.scrollTop = t.scrollHeight; placed.current = t.scrollTop; }
    };
    fit();
    const ro = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(fit);
    ro?.observe(f);
    ro?.observe(t);
    window.addEventListener('scroll', fit, true);
    window.addEventListener('resize', fit);
    // The wheel over the composer scrolls the chat too (one scroll area), unless its text box can scroll.
    const wheel = (e: WheelEvent) => {
      const box = composer.current && composer.current.contains(e.target as Node) ? composer.current : null;
      if (composerWheel(e.deltaY, box) === 'composer') return;
      if (e.target instanceof Element && e.target.closest('.scope-picker, .chat-menu')) return;
      e.preventDefault();
      userAt.current = Date.now();
      t.scrollBy({ top: e.deltaMode === 1 ? e.deltaY * 16 : e.deltaY });
    };
    f.addEventListener('wheel', wheel, { passive: false });
    return () => { ro?.disconnect(); window.removeEventListener('scroll', fit, true); window.removeEventListener('resize', fit); f.removeEventListener('wheel', wheel); };
  }, []);
  const jobs = useRef(new Map<string, { job: string | null; timer: number | null; live: boolean }>());
  const requestRef = useRef(requestFor);
  requestRef.current = requestFor;
  const groundRef = useRef(ground);
  groundRef.current = ground;
  const fallbackRef = useRef(fallback);
  fallbackRef.current = fallback;
  const pageFirstRef = useRef(pageFirst);
  pageFirstRef.current = pageFirst;
  const fallbackForRef = useRef(fallbackFor);
  fallbackForRef.current = fallbackFor;
  const ownAnswerRef = useRef(ownAnswer);
  ownAnswerRef.current = ownAnswer;
  const summarizeRef = useRef(summarize);
  summarizeRef.current = summarize;

  const commit = useCallback((next: Chat) => {
    chatRef.current = next;
    setChat(next);
    saveChat(sessionStore(), chatKey, next);
  }, [chatKey]);

  useEffect(() => { let live = true; void answerStatus(connectionId).then((s) => { if (live) { setModelOn(s?.available === true); setModelName(s?.available ? (s.backend !== 'local' ? s.by : (s.modelName ?? s.model)) : null); setBackend(s?.available && s.backend !== 'local' && s.by ? s.by : "ax's local model"); } }); return () => { live = false; }; }, [connectionId]);

  /** Stops the job writing `replyId`, if any; the answer keeps what it has. */
  const stopJob = useCallback((replyId: string, mark: boolean) => {
    const run = jobs.current.get(replyId);
    if (!run) return;
    run.live = false;
    if (run.timer !== null) window.clearTimeout(run.timer);
    if (run.job) void callTool(connectionId, ANSWER_TOOL, { action: 'cancel', job: run.job }).catch(() => {});
    jobs.current.delete(replyId);
    const m = chatRef.current.messages.find((x) => x.id === replyId);
    if (mark && m && (m.state === 'pending' || m.state === 'streaming')) commit(settleReply(chatRef.current, replyId, { state: m.text ? 'stopped' : 'failed' }));
    if (m && (m.summaryState === 'pending' || m.summaryState === 'streaming')) commit(update(chatRef.current, replyId, { summaryState: m.summary ? 'done' : 'failed' }));
  }, [commit, connectionId]);

  /**
   * Runs one `ax_answer` job for `question` and hands its text to `onText` as it grows;
   * `onFail` when it cannot start, errors, stays silent or ends with nothing that passes the
   * grounding check. Tracked under `replyId`, so Stop and leaving the page end it.
   */
  const modelJob = useCallback(async (
    replyId: string,
    question: ChatMessage,
    onText: (text: string, done: boolean, rate: number, reaction: string | null, by: string) => void,
    onFail: () => void,
  ) => {
    const state = { job: null as string | null, timer: null as number | null, live: true };
    jobs.current.set(replyId, state);
    const fail = () => { jobs.current.delete(replyId); if (state.live) onFail(); };
    try {
      // Earlier answers go along only as far as they passed the grounding check.
      const g = groundRef.current;
      const earlier = contextFor(chatRef.current, replyId).map((t) => (t.role === 'assistant' && g ? { ...t, text: g(t.text, true) } : t));
      const result = await callTool(connectionId, ANSWER_TOOL, await Promise.resolve(requestRef.current(question.text, earlier)));
      state.job = result.isError ? null : parseStart(result.structuredContent);
    } catch {
      state.job = null;
    }
    if (!state.live) { if (state.job) void callTool(connectionId, ANSWER_TOOL, { action: 'cancel', job: state.job }).catch(() => {}); return; }
    if (!state.job) { fail(); return; }
    const started = Date.now();
    const poll = async () => {
      if (!state.live || !state.job) return;
      try {
        const result = await callTool(connectionId, ANSWER_TOOL, { action: 'poll', job: state.job });
        const p = result.isError ? null : parsePoll(result.structuredContent);
        if (!state.live) return;
        if (!p || (p.error && !p.text)) { fail(); return; }
        if (!p.done && !p.text && Date.now() - started > SILENT_MS) {
          void callTool(connectionId, ANSWER_TOOL, { action: 'cancel', job: state.job }).catch(() => {});
          fail();
          return;
        }
        if (p.done) {
          const g = groundRef.current;
          const kept = g ? g(p.text, true, question.text) : p.text;
          // Every line dropped by the check (or no text at all) is no answer.
          if (!kept.trim()) { fail(); return; }
          jobs.current.delete(replyId);
        }
        onText(p.text, p.done, p.tokensPerSec, p.reaction, p.by);
        if (!p.done) state.timer = window.setTimeout(() => void poll(), POLL_MS);
      } catch {
        fail();
      }
    };
    void poll();
  }, [connectionId]);

  /**
   * Writes the answer `replyId` waits for: with the model when it is on, else the page's own
   * answer. The page's answer also stands in when the model fails, with a note that says so.
   */
  const run = useCallback(async (replyId: string) => {
    const question = questionOf(chatRef.current, replyId);
    if (!question) return;
    const first = chatRef.current.messages[0]?.id === question.id;
    const own = (fellBack: boolean) => {
      const page = fallbackForRef.current ? fallbackForRef.current(question.text, first) : first ? fallbackRef.current : null;
      if (!page) return false;
      commit(settleReply(chatRef.current, replyId, { text: page.text, state: 'done', byPage: true, at: Date.now(), ...(fellBack ? { fellBack: true } : {}) }));
      return true;
    };
    const failed = () => { if (!own(true)) commit(settleReply(chatRef.current, replyId, { state: 'failed' })); };
    const laidOut = (await Promise.resolve(ownAnswerRef.current?.(question.text, first, chatPeriod(chatRef.current, replyId))).catch(() => null)) ?? null;
    if (laidOut) {
      commit(settleReply(chatRef.current, replyId, { text: laidOut.text, state: 'done', byPage: true, at: Date.now(), ...(laidOut.view ? { view: laidOut.view } : {}), ...(laidOut.period ? { period: laidOut.period } : {}) }));
      return;
    }
    const status = await answerStatus(connectionId);
    const on = status?.available === true;
    setModelOn(on);
    if (!on) { if (!own(false)) commit(settleReply(chatRef.current, replyId, { state: 'failed' })); return; }
    if (first && pageFirstRef.current && own(false)) {
      // ax's own answer stands; the model may add a short grounded summary on top.
      if (!summarizeRef.current) return;
      commit(update(chatRef.current, replyId, { summaryState: 'pending' }));
      await modelJob(replyId, question,
        (text, done, _rate, _reaction, by) => commit(update(chatRef.current, replyId, { summary: text, summaryState: done ? 'done' : 'streaming', ...(by ? { by } : {}) })),
        () => commit(update(chatRef.current, replyId, { summary: '', summaryState: 'failed' })));
      return;
    }
    // Only a slow answer gets ax's 👀 on the question, gone once the answer is written.
    const looking = window.setTimeout(() => commit(markLooking(chatRef.current, replyId)), LOOKING_AFTER_MS);
    await modelJob(replyId, question, (text, done, rate, _reaction, by) => {
      if (text) window.clearTimeout(looking);
      const patch = { text, state: done ? 'done' : text ? 'streaming' : 'pending', tokensPerSec: rate, by } as const;
      commit(text || done ? settleReply(chatRef.current, replyId, patch) : update(chatRef.current, replyId, patch));
    }, () => { window.clearTimeout(looking); failed(); });
    window.clearTimeout(looking);
  }, [commit, connectionId, modelJob]);

  // Jobs stop when the page goes away.
  useEffect(() => () => { for (const id of [...jobs.current.keys()]) stopJob(id, true); }, [stopJob]);

  // A new question in the page's search box starts a new chat with it.
  useEffect(() => {
    const q = seed.trim();
    if (!q || !ready || chatRef.current.seed === q) return;
    for (const id of [...jobs.current.keys()]) stopJob(id, false);
    const r = ask(emptyChat(q), q);
    commit(r.chat);
    follow(r.questionId);
    void run(r.replyId);
  }, [seed, ready, commit, run, stopJob]);

  // The thread sticks to its end: a sent question, a streaming answer and anything that grows in
  // it afterwards (a table, a file tree) keep the end in view. Scrolling up on purpose lets go and
  // shows "Jump to latest"; scrolling back to the end sticks again.
  const stuck = useRef(true);
  const toEnd = () => {
    const box = thread.current;
    if (!box) return;
    box.scrollTop = box.scrollHeight;
    placed.current = box.scrollTop;
  };
  useLayoutEffect(() => { if (stuck.current) toEnd(); }, [chat]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    const box = thread.current;
    if (!box || typeof MutationObserver === 'undefined') return;
    const grew = () => { if (stuck.current) toEnd(); };
    const mo = new MutationObserver(grew);
    mo.observe(box, { childList: true, subtree: true, characterData: true });
    const ro = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(grew);
    ro?.observe(box);
    return () => { mo.disconnect(); ro?.disconnect(); };
  }, []); // eslint-disable-line react-hooks/exhaustive-deps
  // When the person last touched the thread (wheel, touch, keys, the scrollbar): only their scroll lets go.
  const userAt = useRef(0);
  const unpin = () => { pin.current = null; userAt.current = Date.now(); };
  const onScroll = () => {
    const box = thread.current;
    if (!box) return;
    const end = box.scrollHeight - box.scrollTop - box.clientHeight < 8;
    // Up from where the page put it, by the person (wheel, keys, scrollbar): stop following.
    if (box.scrollTop < placed.current - 2 && Date.now() - userAt.current < 600) stuck.current = false;
    if (end) stuck.current = true;
    placed.current = box.scrollTop;
    setAtBottom(stuck.current || box.scrollHeight - box.scrollTop - box.clientHeight < 48);
  };
  /** A new question: follow the conversation to its end again. */
  const follow = (questionId: string | null) => { pin.current = questionId; stuck.current = true; setAtBottom(true); window.requestAnimationFrame(toEnd); };
  const toLatest = () => {
    stuck.current = true;
    const box = thread.current;
    pin.current = null;
    // The jump is ours, not the person's: a wheel that is still settling must not let go again.
    userAt.current = 0;
    if (box) box.scrollTo({ top: box.scrollHeight, behavior: 'smooth' });
    setAtBottom(true);
    // Land exactly on the end, also when the smooth scroll was cut short.
    window.setTimeout(() => { if (stuck.current) toEnd(); }, 450);
  };

  // The composer grows with its text, up to eight lines.
  useLayoutEffect(() => {
    const el = composer.current;
    if (!el) return;
    el.style.height = 'auto';
    el.style.height = `${Math.min(el.scrollHeight, 200)}px`;
  }, [draft]);

  const writing = busy(chat);
  const send = (e?: FormEvent) => {
    e?.preventDefault();
    const text = draft.trim();
    if (!text || writing) return;
    if (editing) {
      const r = editAndResend(chatRef.current, editing, text);
      setEditing(null);
      if (!r) return;
      commit(r.chat);
      setDraft('');
      follow(editing);
      void run(r.replyId);
      return;
    }
    const r = ask(chatRef.current, text);
    commit(r.chat);
    setDraft('');
    follow(r.questionId);
    void run(r.replyId);
  };
  // "/" in the composer: the scope picker, filtered by what follows it. Escape closes it for that "/".
  const [caret, setCaret] = useState(0);
  const [closedAt, setClosedAt] = useState<number | null>(null);
  const [activeOption, setActiveOption] = useState(0);
  const slashRaw = scopes ? slashAt(draft, caret) : null;
  const slash = slashRaw && slashRaw.start !== closedAt ? slashRaw : null;
  const scopeChoices = useMemo(() => (slash && scopes ? scopeOptions(slash.query, scopes.catalog, scopes.chosen) : []), [slash?.query, slash !== null, scopes]); // eslint-disable-line react-hooks/exhaustive-deps
  const slashOpen = slash !== null;
  useEffect(() => { setActiveOption(0); }, [slash?.query]);
  useEffect(() => { if (slashOpen) scopes?.onOpen?.(); }, [slashOpen]); // eslint-disable-line react-hooks/exhaustive-deps
  const pickScope = (o: ScopeOption) => {
    if (!scopes || !slash) return;
    scopes.onChange(addScope(scopes.chosen, o.scope));
    const next = withoutSlash(draft, slash);
    setDraft(next);
    setCaret(next.length);
    focusComposer();
  };
  // A chip's own button opens the picker for its kind.
  const openPicker = (kind: string) => {
    const base = draft && !/\s$/.test(draft) ? `${draft} ` : draft;
    const next = `${base}/${kind} `;
    setClosedAt(null);
    setDraft(next);
    setCaret(next.length);
    focusComposer();
  };
  const onComposerKey = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (slash) {
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
        e.preventDefault();
        const n = scopeChoices.length;
        if (n) setActiveOption((i) => (i + (e.key === 'ArrowDown' ? 1 : n - 1)) % n);
        return;
      }
      if ((e.key === 'Enter' || e.key === 'Tab') && !e.shiftKey && scopeChoices[activeOption]) { e.preventDefault(); pickScope(scopeChoices[activeOption]!); return; }
      if (e.key === 'Escape') { e.preventDefault(); setClosedAt(slash.start); return; }
    }
    if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) { e.preventDefault(); send(); }
    else if (e.key === 'Escape' && editing) { e.preventDefault(); setEditing(null); setDraft(''); }
  };
  // The composer grows with its text, up to a third of the window.
  const grow = (el: HTMLTextAreaElement) => { el.style.height = 'auto'; el.style.height = `${Math.min(el.scrollHeight, Math.round(window.innerHeight / 3))}px`; };
  useLayoutEffect(() => { if (composer.current) grow(composer.current); }, [draft]);
  const focusComposer = () => window.requestAnimationFrame(() => {
    const el = composer.current;
    if (!el) return;
    el.focus();
    el.setSelectionRange(el.value.length, el.value.length);
  });
  const copy = (text: string, what = 'Copied') => {
    void navigator.clipboard?.writeText(text).then(() => toast('ok', what), () => toast('err', 'The text could not be copied'));
  };
  const newChat = () => {
    for (const id of [...jobs.current.keys()]) stopJob(id, false);
    commit(emptyChat(seed.trim()));
    onNewChat?.();
    setEditing(null);
    setDraft('');
    focusComposer();
  };
  const stop = () => { if (writing) stopJob(writing.id, true); };

  const latestRate = [...chat.messages].reverse().find((m) => m.role === 'assistant' && (m.tokensPerSec ?? 0) > 0)?.tokensPerSec ?? 0;
  const latestBy = [...chat.messages].reverse().find((m) => m.role === 'assistant' && m.by)?.by ?? "ax's local model";
  const local = latestBy === "ax's local model";
  const description = modelOn === false
    ? 'ax\'s answer model is off: the page answers the first question; follow-ups need one (Settings → Local models).'
    : `Answers by ${backend ?? latestBy}${about ? ` ${about}` : ''}${local && latestRate > 0 ? ` · ${Math.round(latestRate)} tokens/s` : ''}. Follow-ups keep the earlier turns.`;
  const firstQuestion = chat.messages[0]?.id;
  const moved = chatPeriod(chat);
  // A model answer is shown and copied only as far as it passes the grounding check.
  const shownText = (m: ChatMessage) => (m.role === 'assistant' && !m.byPage && ground ? ground(m.text, m.state !== 'streaming', questionOf(chat, m.id)?.text) : m.text);

  return (
    <section className={`card chat-card${chat.messages.length > 0 ? ' has-thread' : ''}`} aria-label={title} data-testid="answer-chat">
      <div className="card-head">
        <div className="card-head-text">
          <h2 className="card-title">{title}</h2>
          <p className="card-desc">{description}</p>
        </div>
        <div className="card-actions">
          <button type="button" className="btn btn-subtle btn-sm" onClick={newChat} disabled={chat.messages.length === 0} data-testid="chat-new">
            <Icon name="add" /> New chat
          </button>
        </div>
      </div>
      <div className="chat-thread-wrap">
        <div ref={thread} className="chat-thread" onScroll={onScroll} onWheel={unpin} onTouchMove={unpin} onKeyDown={unpin} onPointerDown={unpin} role="log" aria-label="Conversation" aria-live="polite" tabIndex={0} data-testid="chat-thread">
          {chat.messages.length === 0 && (
            <div className="chat-empty">
              <AxMark />
              <p>{seed.trim() ? 'A new chat. Ask ax a question below.' : 'Ask a question in the search box above, or below, and ax answers from what it found.'}</p>
            </div>
          )}
          {/* fixed-list: one chat of a few turns, kept in sessionStorage */}
          {chat.messages.map((m, i) => {
            const mine = m.role === 'user';
            // Messages in a row from the same sender group under one avatar.
            const grouped = chat.messages[i - 1]?.role === m.role;
            const handlers = {
              onReact: (anchor: HTMLElement) => setPicker({ id: m.id, anchor }),
              onReply: () => { setDraft((d) => quote(m) + d); focusComposer(); },
              onCopy: () => copy(shownText(m)),
              onCopyMarkdown: () => copy(asMarkdown({ ...m, text: shownText(m) }, UI_LOCALE), 'Copied as Markdown'),
              onEdit: mine && !writing ? () => { setEditing(m.id); setDraft(m.text); focusComposer(); } : null,
              onRegenerate: !mine && !writing ? () => {
                const r = regenerate(chatRef.current, m.id);
                if (!r) return;
                commit(r.chat);
                follow(m.replyTo ?? null);
                void run(r.replyId);
              } : null,
              onDelete: () => {
                for (const x of chatRef.current.messages) if (x.id === m.id || x.replyTo === m.id) stopJob(x.id, false);
                commit(remove(chatRef.current, m.id));
              },
            };
            const rich = !mine && (m.state === 'done' || m.state === 'streaming' || m.state === 'stopped') ? renderAnswer?.(m, m.replyTo === firstQuestion, shownText(m), questionOf(chat, m.id)?.text ?? '') ?? null : null;
            return (
              <article key={m.id} data-msg={m.id} className={`chat-msg chat-msg--${m.role}${grouped ? ' is-grouped' : ''}${editing === m.id ? ' is-editing' : ''}`} data-testid={`chat-msg-${m.role}`} aria-label={mine ? 'Your message' : 'ax\'s answer'} tabIndex={-1}>
                <div className="chat-avatar" aria-hidden="true">{mine ? <Icon name="account" /> : <AxMark />}</div>
                <div className="chat-col">
                  <div className="chat-bubble">
                    {mine ? <UserText text={m.text} />
                      : m.state === 'pending' ? <Thinking label={`${backend ?? "ax's model"} is writing`} />
                        : m.state === 'failed' ? (
                          <p className="chat-failed" role="alert">
                            <Icon name="warning" /> {modelOn === false ? 'Follow-up questions need ax\'s answer model. Turn one on under Settings → Local models.' : 'ax\'s model could not answer this.'}
                            {modelOn !== false && handlers.onRegenerate && <button type="button" className="hx-link" onClick={handlers.onRegenerate}>Try again</button>}
                          </p>
                        )
                          : <>
                            {m.byPage && <Summary message={m} ground={ground} backend={backend ?? "ax's model"} />}
                            {rich ?? <AnswerText message={m} shown={shownText(m)} />}
                            {m.fellBack && <p className="chat-fellback" data-testid="chat-fellback"><Icon name="info" /> ax's model gave no usable answer, so this is ax's own answer from what it found.</p>}
                          </>}
                  </div>
                  <div className="chat-foot">
                    {m.reactions.length > 0 && (
                      <ul className="chat-reactions" aria-label="Reactions">
                        {m.reactions.map((r) => {
                          const who = r.ax && r.mine ? 'You and ax' : r.ax ? 'ax' : 'You';
                          return (
                            <li key={r.emoji}>
                              <button type="button" className={`chat-reaction${r.mine ? ' is-mine' : ''}`} aria-pressed={r.mine} aria-label={`${r.emoji} ${reactionCount(r)}: ${who} reacted. ${r.mine ? 'Remove your reaction' : 'Add yours'}`} title={`${who} reacted with ${r.emoji}`} onClick={() => commit(toggleReaction(chatRef.current, m.id, r.emoji))} data-testid="chat-reaction">
                                <span className="chat-reaction-emoji">{r.emoji}</span><span className="num">{reactionCount(r)}</span>
                              </button>
                            </li>
                          );
                        })}
                        <li>
                          <button type="button" className="chat-reaction chat-reaction--add" aria-label="Add reaction" title="Add reaction" onClick={(e) => setPicker({ id: m.id, anchor: e.currentTarget })}>
                            <Icon name="reactions" />
                          </button>
                        </li>
                      </ul>
                    )}
                    <p className="chat-meta">
                      <span className="sr-only">{mine ? 'You' : 'ax'}, </span>
                      <time className="chat-time" dateTime={new Date(m.at).toISOString()} title={fullTime(m.at)}>{timeOf(m.at)}</time>
                      {m.edited && <span className="chat-note">edited</span>}
                      {m.byPage && !m.fellBack && !m.summaryState && <span className="chat-note">by ax, not the model</span>}
                      {m.byPage && m.summaryState === 'done' && m.by && <span className="chat-note" data-testid="chat-by">summary by {m.by}</span>}
                      {!m.byPage && m.by && m.state !== 'pending' && <span className="chat-note" data-testid="chat-by">by {m.by}</span>}
                      {m.state === 'stopped' && <span className="chat-note">stopped</span>}
                    </p>
                    {m.state !== 'pending' && <MessageActions handlers={handlers} forceOpen={picker?.id === m.id} />}
                  </div>
                </div>
              </article>
            );
          })}
        </div>
        {!atBottom && chat.messages.length > 0 && (
          <button type="button" className="chat-latest" onClick={toLatest} data-testid="chat-latest"><Icon name="arrow-down" /> Jump to latest</button>
        )}
      </div>
      <form ref={composerForm} className={`chat-composer${editing ? ' is-editing' : ''}`} onSubmit={send}>
        {editing && (
          <p className="chat-editing"><Icon name="edit" /> Editing your message; sending it again drops what came after it. <button type="button" className="hx-link" onClick={() => { setEditing(null); setDraft(''); }}>Cancel</button></p>
        )}
        <div className="chat-compose-row">
          {scopes ? (
            <ul className="chat-scope" aria-label="What the question is about" data-testid="chat-scope">
              {/* fixed-list: the few scopes of the next question */}
              {[...(scopes.chosen.some((x) => x.kind === 'period') ? [] : [moved ? { kind: 'period' as const, value: moved.label, label: moved.label, since: moved.since, until: moved.until } : scopes.implicit].filter((x): x is Scope => x !== null).map((x) => ({ s: x, implicit: true }))), ...scopes.chosen.map((x) => ({ s: x, implicit: false }))].map(({ s: sc, implicit }) => (
                <li key={`${sc.kind}:${sc.value}`} className={`chat-scope-chip is-scope${implicit ? ' is-implicit' : ''}`} data-testid="scope-chip" data-kind={sc.kind}>
                  <button type="button" className="scope-chip-main" title={implicit ? `${KIND_LABEL[sc.kind]} from the question. A question about a topic searches all time; choose a period to keep one.` : `Change the ${KIND_LABEL[sc.kind].toLowerCase()}`} onClick={() => openPicker(KIND_LABEL[sc.kind])}>
                    <Icon name={KIND_ICON[sc.kind]} /> {sc.label}
                  </button>
                  <button type="button" className="scope-chip-x" aria-label={`Remove ${sc.label}`} title="Remove" onClick={() => scopes.onChange(implicit ? addScope(scopes.chosen, { kind: 'period', value: 'All time', label: 'All time', since: null, until: null }) : removeScope(scopes.chosen, sc))} data-testid="scope-remove">
                    <Icon name="close" />
                  </button>
                </li>
              ))}
              {scope.slice(periodChip ? 1 : 0).map((s) => <li key={s} className="chat-scope-chip"><Icon name="filter" /> {s}</li>)}
              <li><button type="button" className="chat-scope-chip scope-add" title="Add a scope (or type /)" onClick={() => openPicker('')} data-testid="scope-add"><Icon name="add" /> Scope</button></li>
            </ul>
          ) : scope.length > 0 && (
            <ul className="chat-scope" aria-label="What the question is about" data-testid="chat-scope">
              {/* fixed-list: the few parts of the question's scope */}
              {(periodChip && moved ? [moved.label, ...scope.slice(1)] : scope).map((s) => <li key={s} className="chat-scope-chip"><Icon name="filter" /> {s}</li>)}
            </ul>
          )}
          <textarea
            ref={composer}
            rows={1}
            value={draft}
            onChange={(e) => { if (closedAt !== null && e.target.value[closedAt] !== '/') setClosedAt(null); setDraft(e.target.value); setCaret(e.target.selectionStart ?? e.target.value.length); grow(e.currentTarget); }}
            onSelect={(e) => setCaret(e.currentTarget.selectionStart ?? 0)}
            role={scopes ? 'combobox' : undefined}
            aria-expanded={scopes ? slashOpen : undefined}
            aria-controls={slashOpen ? 'chat-scope-picker' : undefined}
            aria-activedescendant={slashOpen && scopeChoices[activeOption] ? `chat-scope-picker-${activeOption}` : undefined}
            aria-autocomplete={scopes ? 'list' : undefined}
            onKeyDown={onComposerKey}
            placeholder={writing ? 'ax is writing…' : placeholder}
            aria-label="Message to ax"
            disabled={writing !== null}
            data-testid="chat-composer"
          />
          <div className="chat-compose-bar">
            <div className="chat-options-wrap">
              <button type="button" className="chat-tool" aria-label="Chat options" aria-haspopup="menu" aria-expanded={options} title="Options" onClick={() => setOptions((o) => !o)} data-testid="chat-options">
                <Icon name="add" />
              </button>
              {options && (
                <ChatOptions
                  onClose={() => setOptions(false)}
                  items={[
                    { id: 'new', icon: 'add', label: 'New chat', run: newChat, disabled: chat.messages.length === 0 },
                    { id: 'quote', icon: 'quote', label: 'Reply to the last answer', run: () => { const last = [...chatRef.current.messages].reverse().find((x) => x.role === 'assistant' && x.state === 'done'); if (last) { setDraft((d) => quote({ ...last, text: shownText(last) }) + d); focusComposer(); } }, disabled: !chat.messages.some((x) => x.role === 'assistant' && x.state === 'done') },
                    { id: 'copy', icon: 'copy', label: 'Copy the chat as Markdown', run: () => copy(chatRef.current.messages.map((x) => asMarkdown({ ...x, text: shownText(x) }, UI_LOCALE)).join('\n\n'), 'Chat copied as Markdown'), disabled: chat.messages.length === 0 },
                  ]}
                />
              )}
            </div>
            <span className="chat-model" data-testid="chat-model" title={modelOn === false ? 'Turn on an answer model under Settings → Local models' : 'ax\'s local answer model'}>{modelOn === false ? 'No model' : modelName ?? ''}</span>
            {writing
              ? <button type="button" className="btn chat-send chat-stop" onClick={stop} aria-label="Stop writing" title="Stop"><Icon name="debug-stop" /></button>
              : <button type="submit" className="btn chat-send" disabled={!draft.trim()} aria-label={editing ? 'Send again' : 'Send'} title={editing ? 'Send again' : 'Send'}><Icon name="arrow-up" /></button>}
          </div>
        </div>
        {slash && scopes && <ScopePicker id="chat-scope-picker" options={scopeChoices} active={activeOption} onPick={pickScope} onHover={setActiveOption} loading={scopes.loading} />}
        <p className="chat-hint"><kbd>Enter</kbd> sends · <kbd>Shift</kbd>+<kbd>Enter</kbd> a new line{scopes ? <> · <kbd>/</kbd> a scope</> : null}</p>
      </form>
      {picker && (
        <EmojiPicker
          anchor={picker.anchor}
          onPick={(emoji) => {
            const m = chatRef.current.messages.find((x) => x.id === picker.id);
            // Picking one already there as yours keeps it.
            if (m?.reactions.some((r) => r.emoji === emoji && r.mine)) return;
            commit(toggleReaction(chatRef.current, picker.id, emoji));
          }}
          onClose={() => setPicker(null)}
        />
      )}
    </section>
  );
}
