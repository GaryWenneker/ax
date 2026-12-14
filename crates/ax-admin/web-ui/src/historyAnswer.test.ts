import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { composeAnswer, joinList, languageOf, nothingFor, revealed } from './historyAnswer.ts';
import { periodWords, questionBounds } from './historyTime.ts';
import { groupByDay } from './historyModel.ts';
import { SPINNER_VERBS, spinnerVerb } from './spinnerVerbs.ts';

const at = (s: string) => Date.parse(s);

test('the language of the question decides the language of the answer', () => {
  assert.equal(languageOf('wat heb ik gisteren gedaan?'), 'nl');
  assert.equal(languageOf('what did I do yesterday?'), 'en');
  assert.equal(languageOf('release'), 'en');
});

test('lists read as sentences', () => {
  assert.equal(joinList(['a'], 'en'), 'a');
  assert.equal(joinList(['a', 'b'], 'nl'), 'a en b');
  assert.equal(joinList(['a', 'b', 'c'], 'en'), 'a, b and c');
});

test('a period answer names the day, the main chats and the commits', () => {
  const days = groupByDay(
    [{ project: '/p', session: 's1', title: 'Fix the history page', agent: 'claude', sourceDir: null, turns: [
      { atMs: at('2026-12-11T09:00:00'), turn: 't1', request: 'fix it', answer: null },
      { atMs: at('2026-12-11T10:00:00'), turn: 't2', request: 'and test it', answer: null },
    ] }],
    [{ atMs: at('2026-12-11T11:00:00'), hash: 'abc', subject: 'History: one search box', folder: null }],
  );
  const text = composeAnswer('wat heb ik gisteren gedaan?', { kind: 'overview', sinceMs: 0, untilMs: 0, days }, []).join(' ');
  assert.match(text, /werkte je in 1 chat \(2 verzoeken\), vooral aan “Fix the history page”/);
  assert.match(text, /Er kwam 1 commit bij, als laatste “History: one search box”/);
  const empty = composeAnswer('what did I do yesterday?', { kind: 'overview', sinceMs: 0, untilMs: 0, days: [] }, []);
  assert.deepEqual(empty, ['I found no chats or commits in that period.']);
});

test('a search answer counts what it found and names the newest and the memories', () => {
  const text = composeAnswer('why was the ledger total wrong?', {
    kind: 'search',
    entries: [{ atMs: at('2026-12-10T10:00:00'), kind: 'turn', id: 't', title: 'Fix the ledger total', outcome: 'sums cents now', files: [], commits: [] }],
    chats: [],
  }, [{ id: 'm', kind: 'bug_fix', title: 'Ledger total was off by one cent', excerpt: '', createdAt: null, byMeaning: true }]).join(' ');
  assert.match(text, /I found 1 agent turn\./);
  assert.match(text, /“Fix the ledger total”, with the outcome “sums cents now”/);
  assert.match(text, /1 matching memory: “Ledger total was off by one cent”, some found by meaning/);
  assert.match(composeAnswer('xyz?', null, [])[0] ?? '', /I found nothing about “xyz\?”/);
});

test('an answer appears word by word', () => {
  const ps = ['one two three', 'four five'];
  assert.deepEqual(revealed(ps, 0), { paragraphs: [], done: false });
  assert.deepEqual(revealed(ps, 2), { paragraphs: ['one two'], done: false });
  assert.deepEqual(revealed(ps, 4), { paragraphs: ['one two three', 'four'], done: false });
  assert.deepEqual(revealed(ps, 99), { paragraphs: ps, done: true });
});

test('the waiting words are the CLI spinner words', () => {
  const rust = readFileSync(new URL('../../../ax-cli/src/ui/spinner_verbs.rs', import.meta.url), 'utf8');
  const words = [...rust.matchAll(/^\s*"([^"]+)",/gm)].map((m) => m[1]);
  assert.deepEqual([...SPINNER_VERBS], words);
  assert.equal(spinnerVerb(0, 0), SPINNER_VERBS[0]);
  assert.equal(spinnerVerb(0, 4_000), SPINNER_VERBS[1]);
  assert.equal(spinnerVerb(SPINNER_VERBS.length - 1, 4_000), SPINNER_VERBS[0]);
});

test('a Dutch period question names yesterday, and an empty yesterday says so with its date', () => {
  const now = Date.parse('2026-12-12T11:00:00');
  for (const q of ['wat deed je gisteren', 'wat is er gisteren gedaan?']) {
    const b = questionBounds(q, now);
    assert.equal(b?.label, 'Yesterday', q);
    assert.equal(b?.since, '2026-12-11');
    assert.equal(languageOf(q), 'nl', q);
    const period = { words: periodWords(b!.label, 'nl').toLowerCase(), since: b!.since, until: b!.until };
    assert.deepEqual(composeAnswer(q, { kind: 'overview', days: [] } as never, [], period), ['Niets gevonden voor gisteren (vr 11 dec).']);
  }
  assert.equal(nothingFor({ words: 'yesterday', since: '2026-12-11', until: '2026-12-11' }, 'en'), 'Nothing found for yesterday (Fri 11 Dec).');
  assert.equal(nothingFor({ words: 'last week', since: '2026-11-30', until: '2026-12-06' }, 'en'), 'Nothing found for last week (Mon 30 Nov – Sun 6 Dec).');
});
