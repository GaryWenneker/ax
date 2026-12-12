import assert from 'node:assert/strict';
import { test } from 'node:test';
import { correctionAnswer, layoutAnswer, layoutAsk } from './followUp.ts';
import type { HistoryAnswer } from './historyModel.ts';

const answer: HistoryAnswer = {
  kind: 'overview', sinceMs: 0, untilMs: 0, days: [{
    day: '2026-12-11', requests: 2,
    chats: [{ project: '/Users/gary/io', session: 's1', title: 'Round invoice totals to whole cents', agent: 'claude', sourceDir: '/Users/gary/io/alpha', turns: [{ atMs: 1000, turn: 't1', request: 'x', answer: null }, { atMs: 2000, turn: 't2', request: 'y', answer: null }] }],
    commits: [{ atMs: 3000, hash: '27aec47abc', subject: 'Ledger: never floats (#42)', folder: '/Users/gary/io/alpha', remote: 'git@github.com:acme/ledger.git' }],
  }],
};
const time = (ms: number) => `t${ms}`;
const day = (d: string) => `D${d}`;

test("Gary's follow-ups ask for a layout; other follow-ups do not", () => {
  assert.equal(layoutAsk('kan je die in een lijstje uitschrijven, bijvoorbeeld in een tabel?')?.shape, 'table');
  assert.equal(layoutAsk('zet het in een tabel')?.shape, 'table');
  assert.deepEqual(layoutAsk('alleen de commits, per dag'), { shape: 'list', only: 'commits', group: 'day', oldestFirst: false });
  assert.equal(layoutAsk('sort them oldest first')?.oldestFirst, true);
  assert.equal(layoutAsk('per project graag')?.group, 'project');
  assert.equal(layoutAsk('waarom was de ledger fout?'), null);
  assert.equal(layoutAsk('what did I do yesterday'), null);
});

test('the period is laid out as a table, newest first, commits linked to their forge', () => {
  const md = layoutAnswer(answer, layoutAsk('zet het in een tabel')!, 'nl', time, day)!;
  const lines = md.split('\n');
  assert.equal(lines[0], '| Wanneer | Wat | Soort | Map | Details |');
  assert.match(lines[2]!, /^\| D2026-12-11 t3000 \| Ledger: never floats \(\[#42\]\(https:\/\/github\.com\/acme\/ledger\/pull\/42\)\) \| commit \| alpha \| \[27aec47\]\(https:\/\/github\.com\/acme\/ledger\/commit\/27aec47abc\) \|$/);
  assert.equal(lines[3], '| D2026-12-11 t2000 | Round invoice totals to whole cents | chat | alpha | 2 verzoeken · claude |');
  const commits = layoutAnswer(answer, layoutAsk('only the commits as a list')!, 'en', time, day)!;
  assert.equal(commits.split('\n').length, 1);
  assert.match(commits, /^- D2026-12-11 t3000 · \[27aec47\]/);
  assert.equal(layoutAnswer({ kind: 'search', entries: [], chats: [] }, layoutAsk('tabel')!, 'nl', time, day), null);
  assert.equal(layoutAnswer({ ...answer, days: [] }, layoutAsk('tabel')!, 'nl', time, day), 'Er is niets om op een rij te zetten in deze periode.');
});

test('a correction about the day is answered from the clock, in the language of the message', () => {
  const sat = new Date(2026, 11, 12, 12, 30).getTime();
  assert.equal(correctionAnswer('dat klopt niet. het is zaterdag.', sat, 'gisteren (vrijdag 11 december)', 'nl', 'en-GB'),
    'Klopt, vandaag is zaterdag 12 december; gisteren was vrijdag 11 december. Het overzicht hierboven ging over gisteren (vrijdag 11 december).');
  assert.match(correctionAnswer("that's wrong, today is Saturday", sat, null, 'en', 'en-GB')!, /^Right, today is Saturday 12 December; yesterday was Friday 11 December\.$/);
  assert.equal(correctionAnswer('wat gebeurde er vandaag?', sat, null, 'nl', 'en-GB'), null);
  assert.equal(correctionAnswer('dat klopt niet', sat, null, 'nl', 'en-GB'), null);
});
