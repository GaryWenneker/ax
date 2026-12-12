import assert from 'node:assert/strict';
import { test } from 'node:test';
import { branchOf, parseTurnBody, turnTitle } from './turnMemoryModel.ts';

const BODY = [
  'de animatie werkt, maar ik zou het leuker vinden als die nog iets opzichtiger zijn.',
  '',
  'bijvoorbeeld bekende documenten als typescript',
  '',
  'Files: crates/a/package.json, crates/a/src/Glyph.tsx, docs/SPEC.md (+2 more)',
  '',
  'Chat: 9ed29552-f5a7, turn 12 (transcript: ax durable read --session 9ed29552-f5a7)',
  '',
  'Commits:',
  '- 4ddfb359 Architecture map: a louder selection',
  '- abc1234 Second one',
  '',
  'Changes:',
  'M crates/a/package.json',
  'A crates/a/src/Glyph.tsx',
  'R100 old/x.ts -> new/x.ts',
  '',
  'Outcome: Both changes are in, committed as `4ddfb359` and pushed to `feat/headless-replication`.',
  '',
  '**Bolder selection.** The node keeps its shape.',
].join('\n');

test('a turn body splits into request, files, commits, chat and outcome', () => {
  const t = parseTurnBody(BODY);
  assert.equal(t.request, 'de animatie werkt, maar ik zou het leuker vinden als die nog iets opzichtiger zijn.\n\nbijvoorbeeld bekende documenten als typescript');
  assert.deepEqual(t.commits, [{ hash: '4ddfb359', subject: 'Architecture map: a louder selection' }, { hash: 'abc1234', subject: 'Second one' }]);
  assert.deepEqual(t.chat, { id: '9ed29552-f5a7', turn: 12 });
  assert.equal(t.moreFiles, 2);
  assert.ok(t.outcome.startsWith('Both changes are in'));
  assert.ok(t.outcome.includes('**Bolder selection.**'));
  assert.equal(t.branch, 'feat/headless-replication');
});

test('files appear once: the status from Changes, the others from Files', () => {
  const t = parseTurnBody(BODY);
  assert.deepEqual(t.files, [
    { path: 'crates/a/package.json', status: 'M' },
    { path: 'crates/a/src/Glyph.tsx', status: 'A' },
    { path: 'new/x.ts', status: 'R' },
    { path: 'docs/SPEC.md', status: null },
  ]);
});

test('a body without blocks is its request; a block-like line in the request stays in it', () => {
  assert.deepEqual(parseTurnBody('Just a question\n\nwith two paragraphs'), { request: 'Just a question\n\nwith two paragraphs', files: [], moreFiles: 0, commits: [], chat: null, outcome: '', branch: null });
  const t = parseTurnBody('Fix it\n\nCommits: are they signed?\n\nOutcome: yes');
  assert.equal(t.request, 'Fix it\n\nCommits: are they signed?');
  assert.deepEqual(t.commits, []);
  assert.equal(t.outcome, 'yes');
});

test('the title is the first line, cut at a word', () => {
  assert.equal(turnTitle('short ask\nmore'), 'short ask');
  const long = 'de animatie werkt, maar ik zou het leuker vinden als die nog iets opzichtiger zijn. en wat leuk zou zijn is als je wat mooie icoontjes hebt';
  const t = turnTitle(long, 80);
  assert.ok(t.endsWith('…'));
  assert.ok(t.length <= 81);
  assert.ok(long.startsWith(t.slice(0, -1)));
  assert.equal(long[t.length - 1], ' ', 'cut at a space, not mid-word');
});

test('branchOf reads "pushed to"', () => {
  assert.equal(branchOf('Committed and pushed to feat/x.'), 'feat/x');
  assert.equal(branchOf('Not pushed.'), null);
});
