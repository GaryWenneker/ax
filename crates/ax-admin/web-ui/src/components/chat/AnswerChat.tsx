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
import {
  ask, asMarkdown, busy, contextFor, editAndResend, emptyChat, loadChat, questionOf, quote, reactionCount, regenerate, remove, saveChat,
  setAxReaction, toggleReaction, update, type Chat, type ChatMessage, type ContextTurn,
} from './chatModel';
import EmojiPicker from './EmojiPicker';
import MessageActions from './MessageActions';
import '../../styles/chat.css';

const POLL_MS = 150;
/** A model answer with no text after this long counts as failed, so the page's own answer shows. */
const SILENT_MS = 90_000;

export interface AnswerChatProps {
  /** Which page's chat this is, e.g. "history": it is kept per page for this browser tab. */
  chatKey: string;
  /** The first question, from the page's search box; a new one starts a new chat. */
  seed: string;
  /** What the page found for the seed is there, so the model can be asked. */
  ready: boolean;
  /** The `ax_answer` arguments (action included) for a question and its earlier turns. */
  requestFor: (question: string, conversation: ContextTurn[]) => Record<string, unknown>;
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
  ownAnswer?: ((question: string, first: boolean) => { text: string; reaction: string | null; view?: string } | null) | undefined;
  /** With `pageFirst`: the model also writes a short summary on top of the page's answer (grounded; dropped when it fails). */
  summarize?: boolean;
  /**
   * ax's grounding check over a model answer (model-answers-grounded): what may be
   * shown and copied of it, given the same evidence the model got. Every answer in
   * the chat goes through it: the first, follow-ups, regenerated and resent ones.
   */
  ground?: ((modelText: string, done: boolean) => string) | undefined;
  /** A richer view of an answer (citations, sources); `null` shows its Markdown. */
  renderAnswer?: ((message: ChatMessage, first: boolean, shown: string) => ReactNode | null) | undefined;
  title?: string;
  /** What the model answers from, after "Answers by ax's local model", e.g. "over the top results". */
  about?: string;
  placeholder?: string;
}

function sessionStore() {
  try { return window.sessionStorage; } catch { return null; }
}

const timeOf = (ms: number) => new Date(ms).toLocaleTimeString(UI_LOCALE, { hour: '2-digit', minute: '2-digit' });
const fullTime = (ms: number) => new Date(ms).toLocaleString(UI_LOCALE, { dateStyle: 'full', timeStyle: 'short' });

/** The model's short summary on top of the page's own answer, as far as it passed the grounding check. */
function Summary({ message, ground }: { message: ChatMessage; ground: ((t: string, done: boolean) => string) | undefined }) {
  const st = message.summaryState;
  if (!st) return null;
  if (st === 'pending') return <div className="chat-summary chat-summary--wait"><Thinking label="ax's model is summing up" /></div>;
  const text = message.summary ?? '';
  const shown = ground ? ground(text, st !== 'streaming') : text;
  if (st === 'failed' || (st === 'done' && !shown.trim())) return <p className="chat-fellback" data-testid="chat-summary-none"><Icon name="info" /> No summary from ax's model this time; below is what ax found.</p>;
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
      <Markdown text={text} />
      {live && <span className="typewriter-caret" aria-hidden="true" />}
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

/**
 * A chat with ax's answer model about what the page found: the person's questions
 * on the right, the answers on the left, each with reactions and a hover bar. The
 * first question comes from the page's search box; follow-ups from the composer
 * carry the earlier turns. Kept per page in sessionStorage; New chat clears it.
 */
export default function AnswerChat({ chatKey, seed, ready, requestFor, pageFirst = false, fallback = null, fallbackFor, ownAnswer, summarize = false, ground, renderAnswer, title = 'Chat with ax', about = '', placeholder = 'Ask a follow-up question…' }: AnswerChatProps) {
  const { id: connectionId } = useActiveConnection();
  const toast = useToast();
  const [chat, setChat] = useState<Chat>(() => loadChat(sessionStore(), chatKey));
  const chatRef = useRef(chat);
  const [modelOn, setModelOn] = useState<boolean | null>(null);
  const [draft, setDraft] = useState('');
  const [editing, setEditing] = useState<string | null>(null);
  const [picker, setPicker] = useState<{ id: string; anchor: HTMLElement } | null>(null);
  const [atBottom, setAtBottom] = useState(true);
  const thread = useRef<HTMLDivElement>(null);
  const pin = useRef<string | null>(null);
  const placed = useRef(0);
  const composer = useRef<HTMLTextAreaElement>(null);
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

  useEffect(() => { let live = true; void answerStatus(connectionId).then((s) => { if (live) setModelOn(s?.available === true); }); return () => { live = false; }; }, [connectionId]);

  /** Stops the job writing `replyId`, if any; the answer keeps what it has. */
  const stopJob = useCallback((replyId: string, mark: boolean) => {
    const run = jobs.current.get(replyId);
    if (!run) return;
    run.live = false;
    if (run.timer !== null) window.clearTimeout(run.timer);
    if (run.job) void callTool(connectionId, ANSWER_TOOL, { action: 'cancel', job: run.job }).catch(() => {});
    jobs.current.delete(replyId);
    const m = chatRef.current.messages.find((x) => x.id === replyId);
    if (mark && m && (m.state === 'pending' || m.state === 'streaming')) commit(update(chatRef.current, replyId, { state: m.text ? 'stopped' : 'failed' }));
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
    onText: (text: string, done: boolean, rate: number, reaction: string | null) => void,
    onFail: () => void,
  ) => {
    const state = { job: null as string | null, timer: null as number | null, live: true };
    jobs.current.set(replyId, state);
    const fail = () => { jobs.current.delete(replyId); if (state.live) onFail(); };
    try {
      // Earlier answers go along only as far as they passed the grounding check.
      const g = groundRef.current;
      const earlier = contextFor(chatRef.current, replyId).map((t) => (t.role === 'assistant' && g ? { ...t, text: g(t.text, true) } : t));
      const result = await callTool(connectionId, ANSWER_TOOL, requestRef.current(question.text, earlier));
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
          const kept = g ? g(p.text, true) : p.text;
          // Every line dropped by the check (or no text at all) is no answer.
          if (!kept.trim()) { fail(); return; }
          jobs.current.delete(replyId);
        }
        onText(p.text, p.done, p.tokensPerSec, p.reaction);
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
      let next = update(chatRef.current, replyId, { text: page.text, state: 'done', byPage: true, at: Date.now(), ...(fellBack ? { fellBack: true } : {}) });
      next = setAxReaction(next, question.id, page.reaction);
      commit(next);
      return true;
    };
    const failed = () => { if (!own(true)) commit(update(chatRef.current, replyId, { state: 'failed' })); };
    const laidOut = ownAnswerRef.current?.(question.text, first) ?? null;
    if (laidOut) {
      let next = update(chatRef.current, replyId, { text: laidOut.text, state: 'done', byPage: true, at: Date.now(), ...(laidOut.view ? { view: laidOut.view } : {}) });
      next = setAxReaction(next, question.id, laidOut.reaction);
      commit(next);
      return;
    }
    const status = await answerStatus(connectionId);
    const on = status?.available === true;
    setModelOn(on);
    if (!on) { if (!own(false)) commit(update(chatRef.current, replyId, { state: 'failed' })); return; }
    if (first && pageFirstRef.current && own(false)) {
      // ax's own answer stands; the model may add a short grounded summary on top.
      if (!summarizeRef.current) return;
      commit(update(chatRef.current, replyId, { summaryState: 'pending' }));
      await modelJob(replyId, question,
        (text, done) => commit(update(chatRef.current, replyId, { summary: text, summaryState: done ? 'done' : 'streaming' })),
        () => commit(update(chatRef.current, replyId, { summary: '', summaryState: 'failed' })));
      return;
    }
    await modelJob(replyId, question, (text, done, rate, reaction) => {
      let next = update(chatRef.current, replyId, { text, state: done ? 'done' : text ? 'streaming' : 'pending', tokensPerSec: rate });
      if (reaction && !questionOf(next, replyId)?.reactions.some((r) => r.ax && r.emoji === reaction)) next = setAxReaction(next, question.id, reaction);
      commit(next);
    }, failed);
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

  // The thread follows a growing answer until its question reaches the top (as a chat with
  // Claude does), and stops following when the person scrolls.
  useLayoutEffect(() => {
    const box = thread.current;
    if (!box) return;
    const q = pin.current ? box.querySelector<HTMLElement>(`[data-msg="${pin.current}"]`) : null;
    if (q) box.scrollTop = Math.min(q.offsetTop - 12, box.scrollHeight - box.clientHeight);
    else if (atBottom) box.scrollTop = box.scrollHeight;
    placed.current = box.scrollTop;
    // Once the answer is written the question lets go.
    if (pin.current && !busy(chat)) pin.current = null;
  }, [chat]); // eslint-disable-line react-hooks/exhaustive-deps
  const unpin = () => { pin.current = null; };
  const onScroll = () => {
    const box = thread.current;
    // A scroll the page did not make (the scrollbar, a jump) lets go of the question.
    if (box && Math.abs(box.scrollTop - placed.current) > 2) unpin();
    if (box) setAtBottom(box.scrollHeight - box.scrollTop - box.clientHeight < 48);
  };
  /** Keeps a new question in view at the top while its answer grows under it. */
  const follow = (questionId: string | null) => { pin.current = questionId; setAtBottom(true); };
  const toLatest = () => {
    unpin();
    const box = thread.current;
    if (box) box.scrollTo({ top: box.scrollHeight, behavior: 'smooth' });
    setAtBottom(true);
    unpin();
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
  const onComposerKey = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) { e.preventDefault(); send(); }
    else if (e.key === 'Escape' && editing) { e.preventDefault(); setEditing(null); setDraft(''); }
  };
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
    setEditing(null);
    setDraft('');
    focusComposer();
  };
  const stop = () => { if (writing) stopJob(writing.id, true); };

  const latestRate = [...chat.messages].reverse().find((m) => m.role === 'assistant' && (m.tokensPerSec ?? 0) > 0)?.tokensPerSec ?? 0;
  const description = modelOn === false
    ? 'ax\'s answer model is off: the page answers the first question; follow-ups need one (Settings → Local models).'
    : `Answers by ax's local model${about ? ` ${about}` : ''}${latestRate > 0 ? ` · ${Math.round(latestRate)} tokens/s` : ''}. Follow-ups keep the earlier turns.`;
  const firstQuestion = chat.messages[0]?.id;
  // A model answer is shown and copied only as far as it passes the grounding check.
  const shownText = (m: ChatMessage) => (m.role === 'assistant' && !m.byPage && ground ? ground(m.text, m.state !== 'streaming') : m.text);

  return (
    <section className="card chat-card" aria-label={title} data-testid="answer-chat">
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
        <div ref={thread} className="chat-thread" onScroll={onScroll} onWheel={unpin} onTouchMove={unpin} onKeyDown={unpin} role="log" aria-label="Conversation" aria-live="polite" tabIndex={0} data-testid="chat-thread">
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
            const rich = !mine && (m.state === 'done' || m.state === 'streaming' || m.state === 'stopped') ? renderAnswer?.(m, m.replyTo === firstQuestion, shownText(m)) ?? null : null;
            return (
              <article key={m.id} data-msg={m.id} className={`chat-msg chat-msg--${m.role}${grouped ? ' is-grouped' : ''}${editing === m.id ? ' is-editing' : ''}`} data-testid={`chat-msg-${m.role}`} aria-label={mine ? 'Your message' : 'ax\'s answer'} tabIndex={-1}>
                <div className="chat-avatar" aria-hidden="true">{mine ? <Icon name="account" /> : <AxMark />}</div>
                <div className="chat-col">
                  <div className="chat-bubble">
                    {mine ? <UserText text={m.text} />
                      : m.state === 'pending' ? <Thinking label="ax's model is writing" />
                        : m.state === 'failed' ? (
                          <p className="chat-failed" role="alert">
                            <Icon name="warning" /> {modelOn === false ? 'Follow-up questions need ax\'s answer model. Turn one on under Settings → Local models.' : 'ax\'s model could not answer this.'}
                            {modelOn !== false && handlers.onRegenerate && <button type="button" className="hx-link" onClick={handlers.onRegenerate}>Try again</button>}
                          </p>
                        )
                          : <>
                            {m.byPage && <Summary message={m} ground={ground} />}
                            {rich ?? <AnswerText message={m} shown={shownText(m)} />}
                            {m.fellBack && <p className="chat-fellback" data-testid="chat-fellback"><Icon name="info" /> ax's model gave no usable answer, so this is ax's own answer from what it found.</p>}
                          </>}
                    {m.state !== 'pending' && <MessageActions handlers={handlers} forceOpen={picker?.id === m.id} />}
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
                      {m.byPage && <span className="chat-note">by ax, not the model</span>}
                      {m.state === 'stopped' && <span className="chat-note">stopped</span>}
                    </p>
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
      <form className={`chat-composer${editing ? ' is-editing' : ''}`} onSubmit={send}>
        {editing && (
          <p className="chat-editing"><Icon name="edit" /> Editing your message; sending it again drops what came after it. <button type="button" className="hx-link" onClick={() => { setEditing(null); setDraft(''); }}>Cancel</button></p>
        )}
        <div className="chat-compose-row">
          <textarea
            ref={composer}
            rows={1}
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={onComposerKey}
            placeholder={writing ? 'ax is writing…' : placeholder}
            aria-label="Message to ax"
            disabled={writing !== null}
            data-testid="chat-composer"
          />
          {writing
            ? <button type="button" className="btn chat-send chat-stop" onClick={stop} aria-label="Stop writing" title="Stop"><Icon name="debug-stop" /></button>
            : <button type="submit" className="btn chat-send" disabled={!draft.trim()} aria-label={editing ? 'Send again' : 'Send'} title={editing ? 'Send again' : 'Send'}><Icon name="send" /></button>}
        </div>
        <p className="chat-hint"><kbd>Enter</kbd> sends · <kbd>Shift</kbd>+<kbd>Enter</kbd> a new line</p>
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
