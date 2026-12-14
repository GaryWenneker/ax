import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { Evidence } from './historyEvidence.ts';
import { maybeSystemQuestion, parseFindings, parseRetrieval, parseSystem, retrievalNote, withFindings } from './historyRetrieval.ts';

const RAW = {
  entries: [], chats: [],
  findings: [
    { kind: 'spec', id: 'admin-motion', title: 'Admin motion', snippet: 'Borders animate on focus', atMs: 5, score: 3, complete: true, why: 'animatie, border', path: 'docs/specs/admin-motion/SPEC.md' },
    { kind: 'rule', id: 'reduced-motion', title: 'Respect reduced motion', snippet: '', atMs: 0, score: 2, complete: false, why: '' },
    { kind: 'commit', id: 'abc1234', title: 'Border glow', snippet: '', atMs: 1, score: 1, complete: true, why: '' },
    { kind: 'bogus', id: 'x' },
  ],
  retrieval: { mode: 'semantic', model: 'multilingual-e5-small', reranked: 12 },
};

test('findings, retrieval and system answers are read', () => {
  const f = parseFindings(RAW);
  assert.equal(f.length, 3);
  assert.equal(f[0]!.path, 'docs/specs/admin-motion/SPEC.md');
  assert.deepEqual(parseRetrieval(RAW), { mode: 'semantic', model: 'multilingual-e5-small', reranked: 12, note: null });
  assert.equal(parseSystem(RAW), null);
  assert.deepEqual(parseSystem({ system: 'build', text: 'Built at 14:02.', entries: [] }), { system: 'build', text: 'Built at 14:02.' });
  assert.deepEqual(parseSystem({ system: 'index', entries: [] }, 'Last indexed at 14:30.\n'), { system: 'index', text: 'Last indexed at 14:30.' });
  assert.equal(parseSystem({ system: 'index' }), null);
  assert.deepEqual(parseFindings(null), []);
});

test('the retrieval note says how ax searched', () => {
  assert.equal(retrievalNote({ mode: 'semantic', model: 'multilingual-e5-small', reranked: 12, note: null }).label, 'searched by meaning (multilingual-e5-small)');
  const words = retrievalNote({ mode: 'lexical', model: 'hash-v1', reranked: 0, note: 'no search model is on' });
  assert.equal(words.label, 'searched by words');
  assert.match(words.detail, /no search model is on/);
});

test('specs and rules from the findings join the evidence, numbered on, once', () => {
  const base: Evidence = { n: 1, kind: 'commit', id: 'abc1234', atMs: 1, title: 'Border glow', outcome: null, session: null, project: null, files: [], commits: [], refs: [], score: 1, memoryKind: null };
  const out = withFindings([base], parseFindings(RAW));
  assert.deepEqual(out.map((e) => [e.n, e.memoryKind ?? e.kind, e.id]), [[1, 'commit', 'abc1234'], [2, 'spec', 'admin-motion'], [3, 'rule', 'reduced-motion']]);
  assert.deepEqual(out[1]!.files, ['docs/specs/admin-motion/SPEC.md']);
  assert.equal(withFindings(out, parseFindings(RAW)).length, 3);
});

test('a follow-up about ax itself is recognised by its words', () => {
  assert.ok(maybeSystemQuestion('hoe laat is deze laatste versie gebouwd'));
  assert.ok(maybeSystemQuestion('en wanneer was de laatste index dan gedaan?'));
  assert.ok(!maybeSystemQuestion('geef mij informatie over het animeren van de icons in de sidebar'));
});
