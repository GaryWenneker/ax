// The answer model (`ax_answer`): its status, a streamed answer job, the list of
// running model jobs, and how its Markdown is tidied before it is shown. Pure,
// so it is tested with node.

import type { HistoryAnswer, MemoryHit } from './historyModel.ts';

export interface AnswerStatus {
  available: boolean;
  model: string | null;
  modelName: string | null;
  loaded: boolean;
  built: boolean;
  /** This machine's answer backend: local, claude, copilot, codex or cursor. */
  backend: string;
  /** Who answers, after "by": "Claude CLI" or "ax's local model". */
  by: string;
}

export interface AnswerPoll {
  job: string;
  text: string;
  done: boolean;
  reaction: string | null;
  error: string | null;
  tokens: number;
  elapsedMs: number;
  tokensPerSec: number;
  /** Who wrote it, after "by": "Claude CLI", "Copilot CLI", "ax's local model". */
  by: string;
}

export type JobKind = 'answer' | 'preflight';
export type JobState = 'running' | 'done' | 'cancelled' | 'failed';

export interface ModelJob {
  job: string;
  kind: JobKind;
  prompt: string;
  elapsedMs: number;
  state: JobState;
  /** Preflight: someone chose Wait (the agent or this page), as the server reports it. */
  waiting: boolean;
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string => (typeof v === 'string' ? v : '');
const num = (v: unknown): number => (typeof v === 'number' && Number.isFinite(v) && v >= 0 ? v : 0);

/** `action=status`. `null` when it is not one (an old server, an error). */
export function parseAnswerStatus(raw: unknown): AnswerStatus | null {
  if (!isRecord(raw) || typeof raw.available !== 'boolean') return null;
  return {
    available: raw.available,
    model: text(raw.model) || null,
    modelName: text(raw.modelName) || null,
    loaded: raw.loaded === true,
    built: raw.built !== false,
    backend: text(raw.backend) || 'local',
    by: text(raw.by) || "ax's local model",
  };
}

/** `action=start`: the job id, or `null` when no answer model can answer. */
export function parseStart(raw: unknown): string | null {
  if (!isRecord(raw) || raw.available !== true) return null;
  return text(raw.job) || null;
}

/** `action=poll`. */
export function parsePoll(raw: unknown): AnswerPoll | null {
  if (!isRecord(raw) || typeof raw.done !== 'boolean') return null;
  return {
    job: text(raw.job),
    text: text(raw.text),
    done: raw.done,
    reaction: text(raw.reaction) || null,
    error: text(raw.error) || null,
    tokens: num(raw.tokens),
    elapsedMs: num(raw.elapsedMs),
    tokensPerSec: num(raw.tokensPerSec),
    by: text(raw.by) || "ax's local model",
  };
}

const KINDS: readonly JobKind[] = ['answer', 'preflight'];
const STATES: readonly JobState[] = ['running', 'done', 'cancelled', 'failed'];

/** `action=jobs`: every model job the server knows, running ones first. */
export function parseJobs(raw: unknown): ModelJob[] {
  if (!isRecord(raw) || !Array.isArray(raw.jobs)) return [];
  return raw.jobs.filter(isRecord).filter((j) => text(j.job) !== '').map((j) => ({
    job: text(j.job),
    kind: KINDS.includes(j.kind as JobKind) ? (j.kind as JobKind) : 'answer',
    prompt: text(j.prompt),
    elapsedMs: num(j.elapsedMs),
    state: STATES.includes(j.state as JobState) ? (j.state as JobState) : 'running',
    waiting: j.waiting === true,
  }));
}

/** The jobs to show in the banner: the running ones. */
export function runningJobs(jobs: readonly ModelJob[]): ModelJob[] {
  return jobs.filter((j) => j.state === 'running');
}

/**
 * The jobs the page banner shows: a running preflight that needs longer (an agent's
 * prompt, with Wait / Go on without it). An answer is always written in a chat
 * (History, Search's Ask ax, the project memory question), which shows its own
 * writing indicator and Stop button, so it never shows in the banner.
 */
export function bannerJobs(jobs: readonly ModelJob[]): ModelJob[] {
  return runningJobs(jobs).filter((j) => j.kind === 'preflight');
}

/** "ax's model needs longer for: <prompt…>", the prompt cut short. */
export function jobLine(job: ModelJob, max = 80): string {
  const one = job.prompt.replace(/\s+/g, ' ').trim();
  const cut = one.length > max ? `${one.slice(0, max - 1).trimEnd()}…` : one;
  return job.kind === 'preflight' ? `ax's model needs longer for: ${cut || 'a prompt'}` : `ax's model is writing an answer to: ${cut || 'a question'}`;
}

/**
 * A reaction for the answer written without the model: 🎉 when many commits
 * landed, 🔍 when something was found, 🤔 when nothing was.
 */
export function fallbackReaction(history: HistoryAnswer | null, memories: readonly MemoryHit[]): string {
  let commits = 0;
  let found = memories.some((m) => m.kind !== 'turn');
  if (history?.kind === 'overview') {
    for (const d of history.days) {
      commits += d.commits.length;
      if (d.chats.length > 0 || d.commits.length > 0) found = true;
    }
  } else if (history?.kind === 'search') {
    commits = history.entries.filter((e) => e.kind === 'commit').length;
    if (history.entries.length > 0 || history.chats.length > 0) found = true;
  }
  if (commits >= 5) return '🎉';
  return found ? '🔍' : '🤔';
}

/** JSON indented by two spaces, or `null` when it is not (yet) whole JSON. */
export function prettyJson(source: string): string | null {
  const trimmed = source.trim();
  if (!trimmed || !/^[[{]/.test(trimmed)) return null;
  try {
    return JSON.stringify(JSON.parse(trimmed), null, 2);
  } catch {
    return null;
  }
}

/** XML with one element per line, indented by two spaces; `null` when it is not XML. */
export function prettyXml(source: string): string | null {
  const trimmed = source.trim();
  if (!trimmed.startsWith('<') || !trimmed.endsWith('>')) return null;
  const tokens = trimmed.replace(/>\s*</g, '><').split(/(?=<)|(?<=>)/).map((t) => t.trim()).filter(Boolean);
  const out: string[] = [];
  let depth = 0;
  for (let i = 0; i < tokens.length; i++) {
    const t = tokens[i] ?? '';
    const next = tokens[i + 1] ?? '';
    const after = tokens[i + 2] ?? '';
    if (t.startsWith('</')) {
      depth = Math.max(0, depth - 1);
      out.push(`${'  '.repeat(depth)}${t}`);
    } else if (t.startsWith('<?') || t.startsWith('<!') || t.endsWith('/>')) {
      out.push(`${'  '.repeat(depth)}${t}`);
    } else if (t.startsWith('<')) {
      // <a>text</a> stays on one line.
      if (next && !next.startsWith('<') && after.startsWith('</')) {
        out.push(`${'  '.repeat(depth)}${t}${next}${after}`);
        i += 2;
      } else {
        out.push(`${'  '.repeat(depth)}${t}`);
        depth += 1;
      }
    } else {
      out.push(`${'  '.repeat(depth)}${t}`);
    }
  }
  return out.join('\n');
}

const FENCE_BLOCK = /^```[ \t]*([\w+-]*)[ \t]*\n([\s\S]*?)\n```[ \t]*$/gm;

/**
 * Pretty-prints JSON and XML inside closed fences, so they read well before they
 * are coloured. A fence without a language that holds JSON or XML gets it named.
 * An unclosed fence (still streaming) is left as it is.
 */
export function prettyFences(markdown: string): string {
  return markdown.replace(FENCE_BLOCK, (whole, lang: string, body: string) => {
    const l = lang.toLowerCase();
    if (l === 'json' || l === 'jsonc' || l === '') {
      const json = prettyJson(body);
      if (json !== null) return `\`\`\`json\n${json}\n\`\`\``;
    }
    if (l === 'xml' || l === 'html' || l === 'svg' || l === '') {
      const xml = prettyXml(body);
      if (xml !== null) return `\`\`\`${l || 'xml'}\n${xml}\n\`\`\``;
    }
    return whole;
  });
}

/** A compact copy of what the page found, for the model's context. */
export function startArgs(question: string, history: unknown, memories: unknown): Record<string, unknown> {
  const args: Record<string, unknown> = { action: 'start', question };
  if (isRecord(history)) args.history = history;
  if (isRecord(memories)) args.memories = memories;
  return args;
}
