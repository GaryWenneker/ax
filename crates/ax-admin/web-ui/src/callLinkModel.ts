// What ties a call-log row to the user's request: the prompt a call carries,
// the earlier call a follow-up continues, how much of the answer the log kept
// and how much of a preflight reply was noise. The server sends these; for an
// environment that does not, they are read from the request the call kept.

import { readableLine, unwrapMessage, WRAPPER_TAG } from './envelopeModel.ts';

type Fields = Record<string, unknown>;

/** The call-log fields these helpers read. */
export interface LinkedCall {
  tool: string;
  prompt: string | null;
  originCallId: number | null;
  originPrompt: string | null;
  followUps: readonly number[];
  noiseRatio: number | null;
  responseChars: number;
  responseKeptChars: number | null;
  requestPreview?: string | null;
}

export type FollowUp = { kind: 'model-job'; id: string } | { kind: 'expand'; id: string };

const COMMAND: Record<string, string> = { ax_preflight: 'preflight', ax_answer: 'answer', ax_expand: 'expand', ax_turn: 'turn' };

const text = (v: unknown): string | null => (typeof v === 'string' && v.trim() ? v.trim() : null);
const isFlag = (w: string) => w.startsWith('--') && w.length > 2;

function argsOf(preview: string): Fields | null {
  const t = preview.trim();
  if (!t.startsWith('{')) return null;
  try {
    const v: unknown = JSON.parse(t);
    return v && typeof v === 'object' && !Array.isArray(v) ? (v as Fields) : null;
  } catch {
    return null;
  }
}

/** Words of a command line after the command itself; null when the command is not there. */
function wordsAfter(tool: string, preview: string): string[] | null {
  const command = COMMAND[tool];
  if (!command) return null;
  const words = preview.trim().split(/\s+/);
  const at = words.indexOf(command);
  return at < 0 ? null : words.slice(at + 1);
}

function flagValue(words: readonly string[], flag: string): string | null {
  for (let i = 0; i < words.length; i += 1) {
    const w = words[i] ?? '';
    const rest: string[] = [];
    if (w === flag || w.startsWith(`${flag}=`)) {
      if (w !== flag) rest.push(w.slice(flag.length + 1));
      for (const next of words.slice(i + 1)) {
        if (isFlag(next)) break;
        rest.push(next);
      }
      return text(rest.join(' '));
    }
  }
  return null;
}

function positional(words: readonly string[], valued: readonly string[]): string | null {
  const out: string[] = [];
  let skip = false;
  for (const w of words) {
    if (skip) { skip = false; continue; }
    if (isFlag(w)) { skip = valued.includes(w); continue; }
    out.push(w);
  }
  return text(out.join(' '));
}

/** The user prompt a request carries: preflight `prompt`, answer `question`, turn begin; the JSON arguments or the command line. */
export function derivePrompt(tool: string, preview: string | null | undefined): string | null {
  if (!preview) return null;
  const args = argsOf(preview);
  if (args) {
    if (tool === 'ax_preflight') return text(args.modelJob) ? null : text(args.prompt);
    if (tool === 'ax_answer') return text(args.question);
    if (tool === 'ax_turn') return args.action === 'begin' ? text(args.prompt) : null;
    return null;
  }
  const words = wordsAfter(tool, preview);
  if (!words) return null;
  if (tool === 'ax_preflight') return flagValue(words, '--model-job') ? null : flagValue(words, '--prompt');
  if (tool === 'ax_turn') return words[0] === 'begin' ? flagValue(words, '--prompt') : null;
  if (tool === 'ax_answer') return positional(words, ['--path']);
  return null;
}

/** The earlier call a request continues: a model job (preflight) or an id to expand. */
export function deriveFollowUp(tool: string, preview: string | null | undefined): FollowUp | null {
  if (!preview) return null;
  const args = argsOf(preview);
  const firstWord = (v: string | null) => (v ? v.split(/\s+/)[0] ?? null : null);
  if (tool === 'ax_preflight') {
    const job = args ? text(args.modelJob) : firstWord(flagValue(wordsAfter(tool, preview) ?? [], '--model-job'));
    return job ? { kind: 'model-job', id: job } : null;
  }
  if (tool === 'ax_expand') {
    const id = args ? text(args.id) : firstWord(positional(wordsAfter(tool, preview) ?? [], ['--path', '--session', '--offset', '--limit']));
    return id ? { kind: 'expand', id } : null;
  }
  return null;
}

/** The prompt shown with a call: its own, else (a follow-up) the prompt of the call it continues. */
export function shownPrompt(call: LinkedCall): { text: string; fromOrigin: boolean } | null {
  const own = call.prompt ?? derivePrompt(call.tool, call.requestPreview);
  if (own) return { text: own, fromOrigin: false };
  if (call.originPrompt) return { text: call.originPrompt, fromOrigin: true };
  return null;
}

/** One line of a prompt for a list row: whitespace folded, cut at `max` characters with an ellipsis. */
export function promptLine(prompt: string, max = 140): string {
  // A wrapped prompt (relay, wake, task notification) shows its human text, never the tag.
  const line = (WRAPPER_TAG.test(prompt) ? unwrapMessage(prompt).text || readableLine(prompt) : prompt).replace(/\s+/g, ' ').trim();
  return line.length <= max ? line : `${line.slice(0, Math.max(1, max - 1)).trimEnd()}…`;
}

/** "follow-ups: #47441, #47450". */
export function followUpsLabel(ids: readonly number[]): string | null {
  return ids.length ? `${ids.length === 1 ? 'follow-up' : 'follow-ups'}: ${ids.map((id) => `#${id}`).join(', ')}` : null;
}

/** Whole percent of a 0..1 share. */
export function percentOf(ratio: number): number {
  return Math.round(Math.min(1, Math.max(0, ratio)) * 100);
}

/** "noise 12%" for a measured preflight reply; null when not measured. */
export function noiseLabel(ratio: number | null): string | null {
  return ratio === null || !Number.isFinite(ratio) ? null : `noise ${percentOf(ratio)}%`;
}

/** Outline-badge tone of a noise share: little is fine, a third or more is worth a look. */
export function noiseTone(ratio: number): 'ok' | 'warn' | 'danger' {
  return ratio < 0.15 ? 'ok' : ratio < 0.35 ? 'warn' : 'danger';
}

/** "log keeps the first 4,096 of 7,127 chars the agent got"; null when the log kept all of it. */
export function keptNote(kept: number | null, sent: number, locale = 'en-US'): string | null {
  if (kept === null || kept >= sent) return null;
  return `log keeps the first ${kept.toLocaleString(locale)} of ${sent.toLocaleString(locale)} chars the agent got`;
}
