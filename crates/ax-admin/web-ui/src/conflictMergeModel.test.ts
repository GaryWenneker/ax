import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  blocksOf, bulkKeepCall, diff, foldOf, ignoreCall, hunkChoice, lineKey, mergeText, pickSide, resolveCall, saveBlocker, setHunk, splitLines, statsOf, toggleLine, wordDiff,
  type Change,
} from './conflictMergeModel.ts';

function apply(a: string[], b: string[]): string[] {
  // Rebuilding b from a and the ops proves the diff is a valid edit script.
  const out: string[] = [];
  for (const op of diff(a, b)) {
    if (op.kind === 'eq') { assert.equal(a[op.a], b[op.b]); out.push(a[op.a]!); } else if (op.kind === 'add') out.push(b[op.b]!);
  }
  return out;
}

test('diff rebuilds the right text and keeps every left line once', () => {
  const cases: [string, string][] = [
    ['', ''], ['a', ''], ['', 'a'], ['abc', 'abc'], ['abcabba', 'cbabac'], ['xaxbxc', 'abc'], ['kitten', 'sitting'], ['aaaa', 'aa'],
  ];
  for (const [l, r] of cases) {
    const a = [...l];
    const b = [...r];
    assert.deepEqual(apply(a, b), b, `${l} → ${r}`);
    const left = diff(a, b).filter((o) => o.kind !== 'add').map((o) => (o.kind === 'eq' ? o.a : (o as { a: number }).a));
    assert.deepEqual(left, a.map((_, i) => i));
  }
});

test('diff finds a shortest script', () => {
  const ops = diff([...'abcabba'], [...'cbabac']);
  assert.equal(ops.filter((o) => o.kind !== 'eq').length, 5);
});

test('diff on random texts always rebuilds the right one', () => {
  let seed = 7;
  const rnd = () => { seed = (seed * 1103515245 + 12345) % 2147483648; return seed / 2147483648; };
  for (let t = 0; t < 200; t++) {
    const a = Array.from({ length: Math.floor(rnd() * 30) }, () => 'abcd'[Math.floor(rnd() * 4)]!);
    const b = Array.from({ length: Math.floor(rnd() * 30) }, () => 'abcd'[Math.floor(rnd() * 4)]!);
    assert.deepEqual(apply(a, b), b);
  }
});

test('splitLines drops one trailing newline and handles CRLF', () => {
  assert.deepEqual(splitLines('a\r\nb\n'), ['a', 'b']);
  assert.deepEqual(splitLines(''), []);
});

const LEFT = '# title\nkeep\nold one\nold two\nend';
const RIGHT = '# title\nkeep\nnew one\nend\nextra';

test('blocks number lines on both sides and group hunks', () => {
  const blocks = blocksOf(LEFT, RIGHT);
  assert.deepEqual(blocks.map((b) => b.kind), ['same', 'change', 'same', 'change']);
  const h = blocks[1] as Change;
  assert.deepEqual(h.left.map((l) => l.no), [3, 4]);
  assert.deepEqual(h.right.map((l) => l.no), [3]);
  assert.deepEqual([h.leftAt, h.rightAt], [3, 3]);
  const tail = blocks[3] as Change;
  assert.deepEqual([tail.left.length, tail.leftAt, tail.rightAt], [0, 6, 5]);
  assert.deepEqual(statsOf(blocks), { added: 2, removed: 2, hunks: 2 });
});

test('merging takes a side, a hunk, or single lines', () => {
  const blocks = blocksOf(LEFT, RIGHT);
  assert.equal(mergeText(blocks, pickSide(blocks, 'left')), LEFT);
  assert.equal(mergeText(blocks, pickSide(blocks, 'right')), RIGHT);
  const h = blocks[1] as Change;
  let pick = setHunk(pickSide(blocks, 'left'), h, 'both');
  assert.equal(hunkChoice(pick, h), 'both');
  assert.equal(mergeText(blocks, pick), '# title\nkeep\nold one\nold two\nnew one\nend');
  pick = toggleLine(pick, lineKey(h.id, 'L', 1));
  assert.equal(hunkChoice(pick, h), 'mixed');
  assert.equal(mergeText(blocks, pick), '# title\nkeep\nold one\nnew one\nend');
  pick = setHunk(pick, h, 'none');
  assert.equal(hunkChoice(pick, h), 'none');
  const tail = blocks[3] as Change;
  assert.equal(hunkChoice(pick, tail), 'none');
  assert.equal(hunkChoice(setHunk(pick, tail, 'right'), tail), 'right');
});

test('word diff marks only the words that changed', () => {
  const w = wordDiff('cargo build --release -p ax-cli', 'cargo build --release -p ax-admin');
  assert.deepEqual(w.left.filter((s) => s.changed).map((s) => s.text), ['cli']);
  assert.deepEqual(w.right.filter((s) => s.changed).map((s) => s.text), ['admin']);
  assert.equal(w.left.map((s) => s.text).join(''), 'cargo build --release -p ax-cli');
  const none = wordDiff('alpha', 'beta');
  assert.ok(none.left.every((s) => !s.changed));
});

test('long unchanged runs fold, short ones stay', () => {
  assert.deepEqual(foldOf(20, false, false), { head: 3, tail: 3, hidden: 14 });
  assert.deepEqual(foldOf(20, true, false), { head: 0, tail: 3, hidden: 17 });
  assert.deepEqual(foldOf(8, false, false), { head: 8, tail: 0, hidden: 0 });
});

test('a save keeps and trashes the chosen files', () => {
  const actions = new Map([['a.md', 'keep' as const], ['b.md', 'trash' as const], ['c.md', 'leave' as const]]);
  assert.deepEqual(resolveCall('skill', 'x', 'body', actions), { action: 'resolve', kind: 'skill', id: 'x', body: 'body', keep: ['a.md'], trash: ['b.md'] });
  assert.equal(saveBlocker(actions, 'body', false), null);
  assert.match(saveBlocker(actions, 'body', true) ?? '', /too long/);
  assert.match(saveBlocker(new Map([['a.md', 'leave' as const]]), 'b', false) ?? '', /Choose/);
  assert.match(saveBlocker(new Map([['a.md', 'trash' as const]]), 'b', false) ?? '', /Keep at least/);
});

test('bulk keep gives every own file the text in effect, or trashes the others', () => {
  const side = (path: string, route: string, inEffect: boolean, body = path) => ({ route, path, inEffect, body, hash: `h-${path}`, truncated: false });
  const c = { kind: 'skill', id: 'x', sides: [side('.agents/skills/x/SKILL.md', 'repo', true, 'win'), side('.cursor/skills/x/SKILL.md', 'repo', false), side('team/x', 'global', false)] };
  assert.deepEqual(bulkKeepCall(c, false), { action: 'resolve', kind: 'skill', id: 'x', body: 'win', keep: ['.agents/skills/x/SKILL.md', '.cursor/skills/x/SKILL.md'], trash: [] });
  assert.deepEqual(bulkKeepCall(c, true), { action: 'resolve', kind: 'skill', id: 'x', body: 'win', keep: ['.agents/skills/x/SKILL.md'], trash: ['.cursor/skills/x/SKILL.md'] });
  assert.equal(bulkKeepCall({ ...c, sides: [side('team/x', 'global', true)] }, false), null);
  assert.deepEqual(ignoreCall(c), { action: 'resolve', kind: 'skill', id: 'x', ignore: ['h-.agents/skills/x/SKILL.md', 'h-.cursor/skills/x/SKILL.md', 'h-team/x'] });
});
