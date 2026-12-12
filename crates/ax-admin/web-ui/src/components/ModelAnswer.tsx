import { useEffect, useMemo, useRef, useState } from 'react';
import { useActiveConnection } from '../activeConnection';
import { callTool } from '../api';
import { parseAnswerStatus, parsePoll, parseStart, prettyFences, startArgs, type AnswerStatus } from '../answerModel';
import Markdown from './Markdown';
import Thinking from '../ui/Thinking';
import WritingMark from '../ui/WritingMark';

export const ANSWER_TOOL = 'ax_answer';
const POLL_MS = 150;
const STATUS_MAX_AGE_MS = 30_000;

/** `ax_answer` status per connection, asked at most every 30 s. Any error reads as "no model". */
const statusCache = new Map<string, { at: number; value: Promise<AnswerStatus | null> }>();

export function answerStatus(connectionId: string): Promise<AnswerStatus | null> {
  const hit = statusCache.get(connectionId);
  if (hit && Date.now() - hit.at < STATUS_MAX_AGE_MS) return hit.value;
  const value = callTool(connectionId, ANSWER_TOOL, { action: 'status' })
    .then((r) => (r.isError ? null : parseAnswerStatus(r.structuredContent)))
    .catch(() => null);
  statusCache.set(connectionId, { at: Date.now(), value });
  return value;
}

export type ModelPhase = 'checking' | 'none' | 'thinking' | 'streaming' | 'done' | 'failed';

export interface ModelReply {
  phase: ModelPhase;
  text: string;
  reaction: string | null;
  tokensPerSec: number;
  /** Who wrote it, after "by" ("Claude CLI", "ax's local model"). */
  by?: string;
}

/**
 * Asks the answer model when one is on: starts a job once the found history and
 * memories are there, then reads its text as it grows. The job is cancelled when
 * the question changes or the page goes away. Without a model (or on any error)
 * the phase is `none` or `failed` and the page keeps its own answer.
 */
export function useModelReply(question: string, ready: boolean, history: unknown, memories: unknown): ModelReply {
  const { id: connectionId } = useActiveConnection();
  const [reply, setReply] = useState<ModelReply>({ phase: 'checking', text: '', reaction: null, tokensPerSec: 0 });
  // A refetch of the same search does not start a second job.
  const found = useRef({ history, memories });
  found.current = { history, memories };
  useEffect(() => {
    if (!ready) { setReply({ phase: 'checking', text: '', reaction: null, tokensPerSec: 0 }); return undefined; }
    let live = true;
    let job: string | null = null;
    let finished = false;
    let timer: number | null = null;
    const stop = (phase: ModelPhase) => { finished = true; if (live) setReply((r) => ({ ...r, phase })); };
    const poll = async () => {
      if (!live || !job) return;
      try {
        const result = await callTool(connectionId, ANSWER_TOOL, { action: 'poll', job });
        const p = result.isError ? null : parsePoll(result.structuredContent);
        if (!live) return;
        if (!p) { stop('failed'); return; }
        if (p.error && !p.text) { stop('failed'); return; }
        setReply({ phase: p.done ? 'done' : p.text ? 'streaming' : 'thinking', text: p.text, reaction: p.reaction, tokensPerSec: p.tokensPerSec, by: p.by });
        if (p.done) { finished = true; return; }
        timer = window.setTimeout(() => void poll(), POLL_MS);
      } catch {
        stop('failed');
      }
    };
    void (async () => {
      const status = await answerStatus(connectionId);
      if (!live) return;
      if (!status?.available) { stop('none'); return; }
      setReply({ phase: 'thinking', text: '', reaction: null, tokensPerSec: 0 });
      try {
        const result = await callTool(connectionId, ANSWER_TOOL, startArgs(question, found.current.history, found.current.memories));
        job = result.isError ? null : parseStart(result.structuredContent);
      } catch {
        job = null;
      }
      if (!live) {
        if (job) void callTool(connectionId, ANSWER_TOOL, { action: 'cancel', job }).catch(() => {});
        return;
      }
      if (!job) { stop('none'); return; }
      void poll();
    })();
    return () => {
      live = false;
      if (timer !== null) window.clearTimeout(timer);
      if (job && !finished) void callTool(connectionId, ANSWER_TOOL, { action: 'cancel', job }).catch(() => {});
    };
  }, [connectionId, question, ready]);
  return reply;
}

/** The streamed Markdown of the model: JSON and XML tidied, code coloured, a caret while it writes. */
export function ModelText({ reply }: { reply: ModelReply }) {
  const text = useMemo(() => prettyFences(reply.text), [reply.text]);
  const done = reply.phase === 'done';
  if (reply.phase === 'thinking' || (reply.phase === 'streaming' && !text)) return <Thinking label="ax's model is writing" />;
  return (
    <div className="model-answer" aria-live="polite" aria-busy={!done} data-done={done} data-testid="model-answer">
      <Markdown text={text} urls />
      {!done && <WritingMark />}
    </div>
  );
}
