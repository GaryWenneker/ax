/**
 * The output of an ax command (ax init, ax install) as blocks to draw, instead of the
 * box-drawing characters the terminal shows: each step with its mark, each note box
 * as a titled card, the closing line as the result. Text the CLI prints in another
 * shape stays a plain line.
 */

export type Tone = 'ok' | 'changed' | 'info' | 'warn' | 'error' | 'plain';

export type TermBlock =
  | { kind: 'title'; text: string }
  | { kind: 'step'; tone: Tone; text: string }
  | { kind: 'note'; title: string; lines: string[] }
  | { kind: 'done'; text: string; ok: boolean }
  | { kind: 'command'; text: string }
  | { kind: 'log'; level: string; text: string }
  | { kind: 'text'; text: string };

const ANSI = /\u001b\[[0-9;?]*[ -/]*[@-~]/g;
/** The clack glyphs ax prints, Unicode and ASCII. */
const BAR = /^[│|]\s?/;
const STEP: Record<string, Tone> = { '◆': 'ok', '●': 'info', '▲': 'warn', '■': 'error', '✔': 'ok', '✓': 'ok', '✖': 'error', '✗': 'error', 'ℹ': 'info', '⚠': 'warn' };
const NOTE_OPEN = /^[◇o]\s+(.+?)\s*[─-]*[╮+]\s*$/;
const NOTE_CLOSE = /^[├+][─-]+[╯+]\s*$/;
const NOTE_LINE = /^[│|]\s(.*?)\s*[│|]\s*$/;
/** A tracing line: `2026-12-13T18:42:18.125Z INFO target: message`. */
const LOG = /^\d{4}-\d\d-\d\dT[\d:.]+Z?\s+(TRACE|DEBUG|INFO|WARN|ERROR)\s+(?:[\w:]+:\s+)?(.*)$/;
const OUTRO = /^[└L]\s+(.*)$/;
const INTRO = /^[┌T]\s+(.*)$/;
/** Words in a step that say what happened to a file. */
const VERBS: Record<string, Tone> = { Created: 'ok', Unchanged: 'ok', Updated: 'changed', Removed: 'error', Skipped: 'plain' };

/** One line without its colour codes and trailing blanks. */
export function plain(line: string): string {
  return line.replace(ANSI, '').replace(/\s+$/, '');
}

/** The tone of a step line by its mark, then by the verb in it ("Cursor Updated ~/.cursor/mcp.json"). */
function stepOf(line: string): { tone: Tone; text: string } | null {
  const mark = [...line][0] ?? '';
  const tone = STEP[mark];
  if (!tone) return null;
  const text = line.slice(mark.length).trim();
  const verb = text.split(/\s+/).find((w) => w in VERBS);
  return { tone: tone === 'ok' && verb ? VERBS[verb]! : tone, text };
}

/** The blocks of `lines`, in order. Bare bars and empty lines between steps are left out. */
export function terminalBlocks(lines: readonly string[]): TermBlock[] {
  const out: TermBlock[] = [];
  let note: { title: string; lines: string[] } | null = null;
  for (const raw of lines) {
    const line = plain(raw);
    const trimmed = line.trim();
    if (note) {
      if (NOTE_CLOSE.test(trimmed)) { out.push({ kind: 'note', ...note }); note = null; continue; }
      const m = NOTE_LINE.exec(trimmed);
      note.lines.push(m ? m[1]! : trimmed.replace(BAR, ''));
      continue;
    }
    if (trimmed === '' || /^[│|]$/.test(trimmed)) continue;
    const open = NOTE_OPEN.exec(trimmed);
    if (open) { note = { title: open[1]!.trim(), lines: [] }; continue; }
    if (trimmed.startsWith('$ ')) { out.push({ kind: 'command', text: trimmed.slice(2) }); continue; }
    const log = LOG.exec(trimmed);
    if (log) { out.push({ kind: 'log', level: log[1]!.toLowerCase(), text: log[2]! }); continue; }
    if (/^(Done[.!]|Finished[.!]?)$/.test(trimmed)) { out.push({ kind: 'done', text: trimmed, ok: true }); continue; }
    const outro = OUTRO.exec(trimmed);
    if (outro) { out.push({ kind: 'done', text: outro[1]!.trim(), ok: !/fail|error/i.test(outro[1]!) }); continue; }
    const intro = INTRO.exec(trimmed);
    if (intro) { out.push({ kind: 'title', text: intro[1]!.trim() }); continue; }
    const step = stepOf(trimmed);
    if (step) { out.push({ kind: 'step', ...step }); continue; }
    out.push({ kind: 'text', text: line.replace(BAR, '') });
  }
  if (note) out.push({ kind: 'note', ...note });
  return out;
}

/** A note line as a command and its comment: `ax init  # build …` → ["ax init", "build …"]. */
export function commandParts(line: string): { command: string; comment: string } {
  const at = line.search(/\s#\s/);
  return at < 0 ? { command: line.trim(), comment: '' } : { command: line.slice(0, at).trim(), comment: line.slice(at).replace(/^\s#\s/, '').trim() };
}
