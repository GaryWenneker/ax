/**
 * A line diff between two texts of one rule, skill or agent, and a merge a person
 * builds from it line by line, as in GitKraken: every changed block (a hunk) holds
 * the left lines and the right lines, and each line can be taken or left. The
 * merged text is the unchanged lines plus, per hunk, the taken left lines followed
 * by the taken right lines.
 */

export type Op = { kind: 'eq'; a: number; b: number } | { kind: 'del'; a: number } | { kind: 'add'; b: number };

/** A numbered line: `no` counts from 1 in its own text. */
export interface Line { no: number; text: string }

export type Block =
  | { kind: 'same'; left: Line[]; right: Line[] }
  /** `leftAt`/`rightAt`: the line number the hunk starts at on each side, also when that side is empty. */
  | { kind: 'change'; id: number; left: Line[]; right: Line[]; leftAt: number; rightAt: number };

export type Change = Extract<Block, { kind: 'change' }>;

/** The keys of the taken lines: `<hunk>:L<i>` and `<hunk>:R<i>`. */
export type Pick = ReadonlySet<string>;

export type HunkChoice = 'left' | 'right' | 'both' | 'none' | 'mixed';

export function splitLines(text: string): string[] {
  const lines = text.replace(/\r\n?/g, '\n').split('\n');
  if (lines.length > 1 && lines[lines.length - 1] === '') lines.pop();
  return lines.length === 1 && lines[0] === '' ? [] : lines;
}

/**
 * Myers' O(ND) diff of two sequences. The common head and tail are matched first,
 * and each step keeps only the part of the frontier it reached, so memory grows
 * with the square of the number of edits, not with the length of the texts.
 */
export function diff<T>(a: readonly T[], b: readonly T[]): Op[] {
  let head = 0;
  while (head < a.length && head < b.length && a[head] === b[head]) head++;
  let tail = 0;
  while (tail < a.length - head && tail < b.length - head && a[a.length - 1 - tail] === b[b.length - 1 - tail]) tail++;
  const ops: Op[] = [];
  for (let i = 0; i < head; i++) ops.push({ kind: 'eq', a: i, b: i });
  const n = a.length - head - tail;
  const m = b.length - head - tail;
  const at = (i: number) => a[head + i];
  const bt = (j: number) => b[head + j];
  const middle: Op[] = [];
  if (n === 0) for (let j = 0; j < m; j++) middle.push({ kind: 'add', b: head + j });
  else if (m === 0) for (let i = 0; i < n; i++) middle.push({ kind: 'del', a: head + i });
  else {
    const max = n + m;
    const off = max + 1;
    const v = new Int32Array(2 * max + 3);
    // trace[d]: the frontier at the start of step d, for k in [-d-1, d+1] (at k + d + 1).
    const trace: Int32Array[] = [];
    let found = -1;
    for (let d = 0; d <= max && found < 0; d++) {
      trace.push(v.slice(off - d - 1, off + d + 2));
      for (let k = -d; k <= d; k += 2) {
        const lo = v[off + k - 1] ?? 0;
        const hi = v[off + k + 1] ?? 0;
        let x = k === -d || (k !== d && lo < hi) ? hi : lo + 1;
        let y = x - k;
        while (x < n && y < m && at(x) === bt(y)) { x++; y++; }
        v[off + k] = x;
        if (x >= n && y >= m) { found = d; break; }
      }
    }
    let x = n;
    let y = m;
    const back: Op[] = [];
    for (let d = found; d >= 0; d--) {
      const t = trace[d];
      const get = (k: number) => t![k + d + 1] ?? -1;
      const k = x - y;
      const prevK = k === -d || (k !== d && get(k - 1) < get(k + 1)) ? k + 1 : k - 1;
      const prevX = get(prevK);
      const prevY = prevX - prevK;
      while (x > prevX && y > prevY) { back.push({ kind: 'eq', a: head + x - 1, b: head + y - 1 }); x--; y--; }
      if (d > 0) {
        if (x === prevX) back.push({ kind: 'add', b: head + prevY });
        else back.push({ kind: 'del', a: head + prevX });
      }
      x = prevX;
      y = prevY;
    }
    middle.push(...back.reverse());
  }
  ops.push(...middle);
  for (let i = 0; i < tail; i++) ops.push({ kind: 'eq', a: a.length - tail + i, b: b.length - tail + i });
  return ops;
}

/** The unchanged runs and the hunks between two texts. */
export function blocksOf(leftText: string, rightText: string): Block[] {
  const a = splitLines(leftText);
  const b = splitLines(rightText);
  const blocks: Block[] = [];
  let id = 0;
  let aNext = 1;
  let bNext = 1;
  for (const op of diff(a, b)) {
    const last = blocks[blocks.length - 1];
    if (op.kind === 'eq') {
      const l = { no: op.a + 1, text: a[op.a] ?? '' };
      const r = { no: op.b + 1, text: b[op.b] ?? '' };
      if (last?.kind === 'same') { last.left.push(l); last.right.push(r); } else blocks.push({ kind: 'same', left: [l], right: [r] });
      aNext = op.a + 2;
      bNext = op.b + 2;
      continue;
    }
    let hunk: Change;
    if (last?.kind === 'change') hunk = last;
    else { hunk = { kind: 'change', id: id++, left: [], right: [], leftAt: aNext, rightAt: bNext }; blocks.push(hunk); }
    if (op.kind === 'del') hunk.left.push({ no: op.a + 1, text: a[op.a] ?? '' });
    else hunk.right.push({ no: op.b + 1, text: b[op.b] ?? '' });
  }
  return blocks;
}

export const lineKey = (hunk: number, side: 'L' | 'R', i: number) => `${hunk}:${side}${i}`;

function keysOf(block: Change, side: 'L' | 'R' | 'both'): string[] {
  const out: string[] = [];
  if (side !== 'R') block.left.forEach((_, i) => out.push(lineKey(block.id, 'L', i)));
  if (side !== 'L') block.right.forEach((_, i) => out.push(lineKey(block.id, 'R', i)));
  return out;
}

/** Every hunk taken from one side: where a merge starts. */
export function pickSide(blocks: readonly Block[], side: 'left' | 'right'): Set<string> {
  const out = new Set<string>();
  for (const b of blocks) if (b.kind === 'change') keysOf(b, side === 'left' ? 'L' : 'R').forEach((k) => out.add(k));
  return out;
}

export function setHunk(pick: Pick, block: Change, choice: Exclude<HunkChoice, 'mixed'>): Set<string> {
  const out = new Set(pick);
  keysOf(block, 'both').forEach((k) => out.delete(k));
  if (choice === 'left') keysOf(block, 'L').forEach((k) => out.add(k));
  if (choice === 'right') keysOf(block, 'R').forEach((k) => out.add(k));
  if (choice === 'both') keysOf(block, 'both').forEach((k) => out.add(k));
  return out;
}

export function toggleLine(pick: Pick, key: string): Set<string> {
  const out = new Set(pick);
  if (out.has(key)) out.delete(key); else out.add(key);
  return out;
}

export function hunkChoice(pick: Pick, block: Change): HunkChoice {
  const l = keysOf(block, 'L');
  const r = keysOf(block, 'R');
  const lAll = l.every((k) => pick.has(k));
  const lNone = l.every((k) => !pick.has(k));
  const rAll = r.every((k) => pick.has(k));
  const rNone = r.every((k) => !pick.has(k));
  if (lNone && rNone) return 'none';
  if (lAll && rAll && l.length > 0 && r.length > 0) return 'both';
  if (lAll && rNone && l.length > 0) return 'left';
  if (rAll && lNone && r.length > 0) return 'right';
  if (lAll && rAll) return l.length > 0 ? 'left' : 'right';
  return 'mixed';
}

/** The merged text: the unchanged lines, and per hunk the taken left lines, then the taken right ones. */
export function mergeText(blocks: readonly Block[], pick: Pick): string {
  const out: string[] = [];
  for (const b of blocks) {
    if (b.kind === 'same') { b.left.forEach((l) => out.push(l.text)); continue; }
    b.left.forEach((l, i) => { if (pick.has(lineKey(b.id, 'L', i))) out.push(l.text); });
    b.right.forEach((l, i) => { if (pick.has(lineKey(b.id, 'R', i))) out.push(l.text); });
  }
  return out.join('\n');
}

export interface DiffStats { added: number; removed: number; hunks: number }

export function statsOf(blocks: readonly Block[]): DiffStats {
  let added = 0;
  let removed = 0;
  let hunks = 0;
  for (const b of blocks) if (b.kind === 'change') { hunks++; removed += b.left.length; added += b.right.length; }
  return { added, removed, hunks };
}

/** A piece of a line; `changed` marks the words that differ from the other side. */
export interface Segment { text: string; changed: boolean }

const TOKEN = /\s+|[\p{L}\p{N}_]+|[^\s\p{L}\p{N}_]/gu;

function joinSegments(parts: Segment[]): Segment[] {
  const out: Segment[] = [];
  for (const p of parts) {
    const last = out[out.length - 1];
    if (last && last.changed === p.changed) last.text += p.text; else out.push({ ...p });
  }
  return out;
}

/** The words that differ between two paired lines, as GitHub marks them. */
export function wordDiff(left: string, right: string): { left: Segment[]; right: Segment[] } {
  const a = left.match(TOKEN) ?? [];
  const b = right.match(TOKEN) ?? [];
  if (a.length + b.length > 4000) return { left: [{ text: left, changed: true }], right: [{ text: right, changed: true }] };
  const l: Segment[] = [];
  const r: Segment[] = [];
  for (const op of diff(a, b)) {
    if (op.kind === 'eq') { l.push({ text: a[op.a] ?? '', changed: false }); r.push({ text: b[op.b] ?? '', changed: false }); }
    else if (op.kind === 'del') l.push({ text: a[op.a] ?? '', changed: true });
    else r.push({ text: b[op.b] ?? '', changed: true });
  }
  // A line that shares almost nothing is better shown as changed whole.
  const same = l.filter((s) => !s.changed && s.text.trim()).length;
  if (same === 0) return { left: [{ text: left, changed: false }], right: [{ text: right, changed: false }] };
  return { left: joinSegments(l), right: joinSegments(r) };
}

/** How much of an unchanged run to show: a few lines of context, the rest folded. */
export function foldOf(count: number, first: boolean, last: boolean, context = 3): { head: number; tail: number; hidden: number } {
  const head = first ? 0 : context;
  const tail = last ? 0 : context;
  const hidden = count - head - tail;
  if (hidden < 4) return { head: count, tail: 0, hidden: 0 };
  return { head, tail, hidden };
}

/**
 * What a save does with each file of the conflict. `keep` gets the merged text,
 * `trash` goes to the policy trash, `leave` stays as it is. Only files of this
 * project (route `repo`) can be kept or trashed.
 */
export type FileAction = 'keep' | 'trash' | 'leave';

export interface ResolveCall {
  action: 'resolve';
  kind: string;
  id: string;
  body?: string;
  keep: string[];
  trash: string[];
}

export function resolveCall(kind: string, id: string, body: string, actions: ReadonlyMap<string, FileAction>): ResolveCall {
  const keep = [...actions].filter(([, a]) => a === 'keep').map(([p]) => p);
  const trash = [...actions].filter(([, a]) => a === 'trash').map(([p]) => p);
  return { action: 'resolve', kind, id, ...(keep.length > 0 ? { body } : {}), keep, trash };
}

/** Why a save cannot run yet, or null. */
export function saveBlocker(actions: ReadonlyMap<string, FileAction>, body: string, truncated: boolean): string | null {
  const keep = [...actions.values()].filter((a) => a === 'keep').length;
  const trash = [...actions.values()].filter((a) => a === 'trash').length;
  if (keep === 0 && trash === 0) return 'Choose a file to keep or to trash.';
  if (keep > 0 && truncated) return 'A text is too long to merge here; edit the file by hand.';
  if (keep > 0 && !body.trim()) return 'The merged text is empty.';
  if (keep === 0 && trash === actions.size) return 'Keep at least one file, or ignore the conflict.';
  return null;
}

interface SideLike { route: string; path: string; inEffect: boolean; body: string; hash: string; truncated: boolean }
interface ConflictLike { kind: string; id: string; sides: readonly SideLike[] }

/**
 * Settle a conflict in one go with the text that is in effect: every file of this
 * project gets it, or with `trashOthers` the file in effect is kept and the other
 * files of this project go to the trash. Null when ax cannot do it here: no file of
 * this project, or a text too long to carry.
 */
export function bulkKeepCall(conflict: ConflictLike, trashOthers: boolean): ResolveCall | null {
  const winner = conflict.sides.find((s) => s.inEffect) ?? conflict.sides[0];
  if (!winner || winner.truncated) return null;
  const own = conflict.sides.filter((s) => s.route === 'repo');
  if (own.length === 0) return null;
  const actions = new Map<string, FileAction>();
  if (trashOthers) {
    const keep = own.find((s) => s.path === winner.path) ?? own[0];
    for (const s of own) actions.set(s.path, s === keep ? 'keep' : 'trash');
  } else {
    for (const s of own) actions.set(s.path, 'keep');
  }
  return resolveCall(conflict.kind, conflict.id, winner.body, actions);
}

/** The call that hides a conflict until one of its texts changes. */
export function ignoreCall(conflict: ConflictLike): Record<string, unknown> {
  return { action: 'resolve', kind: conflict.kind, id: conflict.id, ignore: conflict.sides.map((s) => s.hash) };
}
