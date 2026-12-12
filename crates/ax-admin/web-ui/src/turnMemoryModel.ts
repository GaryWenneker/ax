// A turn memory's body as the hook writes it (crates/ax-cli turn_hook.rs `turn_body`):
//
//   <the request>
//
//   Files: a.ts, b.rs (+3 more)
//
//   Chat: <conversation>, turn 4 (transcript: …)
//
//   Commits:
//   - 4ddfb359 Subject
//
//   Changes:
//   M a.ts
//   A b.rs
//
//   Outcome: <the answer, Markdown>
//
// Read into sections, so the blade shows each once and never the raw lines.

export interface TurnCommit {
  hash: string;
  subject: string;
}

export interface TurnFile {
  path: string;
  /** Git's status letter (A, M, D, R…) when the Changes block names it. */
  status: string | null;
}

export interface TurnSections {
  /** What was asked, in full. */
  request: string;
  /** Every file once: the Changes block's (with a status) first, then the Files block's others. */
  files: TurnFile[];
  /** Files the Files block left out ("+3 more"). */
  moreFiles: number;
  commits: TurnCommit[];
  /** The chat the turn was in, as the body names it. */
  chat: { id: string; turn: number | null } | null;
  /** The answer, Markdown; empty when the turn kept none. */
  outcome: string;
  /** The branch the outcome says it pushed to, when it says so. */
  branch: string | null;
}

const OUTCOME = '\n\nOutcome: ';
const BLOCK = /^(Files|Chat|Commits|Changes):/;

/** One chunk of the head as a block, or null when it is no well-formed block (it then stays part of the request). */
function block(chunk: string, into: TurnSections, listed: string[]): boolean {
  const m = BLOCK.exec(chunk);
  if (!m) return false;
  const rest = chunk.slice(m[0].length);
  if (m[1] === 'Files') {
    const line = rest.trim();
    if (!line || line.includes('\n')) return false;
    const more = /\s*\(\+(\d+) more\)$/.exec(line);
    into.moreFiles = more ? Number(more[1]) : 0;
    const list = more ? line.slice(0, more.index) : line;
    listed.push(...list.split(',').map((f) => f.trim()).filter(Boolean));
    return true;
  }
  if (m[1] === 'Chat') {
    const c = /^\s*(\S+?),\s*turn\s+(\d+)/.exec(rest) ?? /^\s*(\S+)/.exec(rest);
    if (!c) return false;
    into.chat = { id: c[1]!.replace(/,$/, ''), turn: c[2] ? Number(c[2]) : null };
    return true;
  }
  const lines = rest.split('\n').map((l) => l.trim()).filter(Boolean);
  if (m[1] === 'Commits') {
    const commits = lines.map((l) => /^-\s+([0-9a-f]{4,64})\s*(.*)$/i.exec(l));
    if (commits.length === 0 || commits.some((c) => !c)) return false;
    into.commits.push(...commits.map((c) => ({ hash: c![1]!, subject: c![2]!.trim() })));
    return true;
  }
  const changes = lines.map((l) => /^([A-Z])\d*\s+(.+)$/.exec(l));
  if (changes.length === 0 || changes.some((c) => !c)) return false;
  for (const c of changes) {
    const path = c![2]!.includes(' -> ') ? c![2]!.split(' -> ').pop()!.trim() : c![2]!.trim();
    if (!into.files.some((f) => f.path === path)) into.files.push({ path, status: c![1]! });
  }
  return true;
}

/** The sections of a turn memory's body; a body that is no turn body comes back as its request alone. */
export function parseTurnBody(body: string): TurnSections {
  const text = body.replace(/\r\n/g, '\n');
  const at = text.indexOf(OUTCOME);
  const head = at >= 0 ? text.slice(0, at) : text;
  const outcome = at >= 0 ? text.slice(at + OUTCOME.length).trim() : '';
  const out: TurnSections = { request: '', files: [], moreFiles: 0, commits: [], chat: null, outcome, branch: branchOf(outcome) };
  const listed: string[] = [];
  const request: string[] = [];
  for (const chunk of head.split(/\n\n+/)) {
    // A chunk that is no well-formed block stays with the request.
    if (!block(chunk.trim(), out, listed)) request.push(chunk);
  }
  for (const path of listed) if (!out.files.some((f) => f.path === path)) out.files.push({ path, status: null });
  out.request = request.join('\n\n').trim();
  return out;
}

/** "pushed to `feat/x`", "pushed to feat/x": the branch an outcome names. */
export function branchOf(outcome: string): string | null {
  const m = /\bpushed (?:it |them )?(?:to|onto) `?([\w./-]+[\w-])`?/i.exec(outcome);
  return m ? m[1]! : null;
}

/** A title from the request: its first line, cut at a word (never mid-word) to `max` characters. */
export function turnTitle(request: string, max = 110): string {
  const line = request.split('\n').map((l) => l.trim()).find(Boolean) ?? '';
  if (line.length <= max) return line;
  const cut = line.slice(0, max);
  const space = cut.lastIndexOf(' ');
  return `${(space > max / 2 ? cut.slice(0, space) : cut).replace(/[\s,.;:–-]+$/, '')}…`;
}
