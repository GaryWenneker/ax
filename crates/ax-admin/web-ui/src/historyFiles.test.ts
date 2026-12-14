import assert from 'node:assert/strict';
import { test } from 'node:test';
import { filesHeadline, filesOfPeriod, isFileQuestion } from './historyFiles.ts';
import { isTimeQuestion, periodWords, questionBounds } from './historyTime.ts';
import { topicOf } from './historyEvidence.ts';

const NOW = Date.parse('2026-12-12T10:00:00');

test("Gary's questions get the right intent and period", () => {
  const files = 'welke bestanden zijn vandaag aangepast';
  assert.ok(isFileQuestion(files));
  assert.ok(!isTimeQuestion(files));
  assert.equal(questionBounds(files, NOW)!.period, 'today');

  const time = 'kan je aangeven hoeveel tijd er gisteren in totaal benut is voor al deze activiteiten';
  assert.ok(isTimeQuestion(time));
  assert.ok(!isFileQuestion(time));
  assert.equal(questionBounds(time, NOW)!.period, 'yesterday');

  const memory = 'kan je mij in een lijstje opsommen wat je met betrekking tot geheugenopslag allemaal in het verleden al gedaan hebt';
  assert.ok(!isFileQuestion(memory) && !isTimeQuestion(memory));
  assert.equal(questionBounds(memory, NOW)!.period, 'all');
  assert.deepEqual(topicOf(memory).words, ['geheugenopslag']);

  assert.ok(isFileQuestion('Which files changed last week?'));
  assert.ok(isFileQuestion('welke bestanden heb ik gisteren gewijzigd?'));
  assert.ok(!isFileQuestion('wat heb ik vandaag gedaan'));
  assert.equal(periodWords('Today', 'nl'), 'Vandaag');
});

test('files of a period: once each, overall status, summed lines, newest commit first', () => {
  const f = (path: string, status: 'A' | 'M' | 'D' | 'R', added: number, removed: number) => ({ path, oldPath: null, status, added, removed, binary: false });
  const files = filesOfPeriod([
    { hash: 'bbb2222', atMs: 2, subject: 'second', folder: '/p', files: [f('src/a.rs', 'M', 3, 1), f('src/old.rs', 'D', 0, 9)] },
    { hash: 'aaa1111', atMs: 1, subject: 'first', folder: '/p', files: [f('src/a.rs', 'A', 10, 0), f('README.md', 'M', 1, 1)] },
  ]);
  assert.deepEqual(files.map((x) => [x.path, x.status, x.added, x.removed, x.commits.map((c) => c.hash)]), [
    ['README.md', 'M', 1, 1, ['aaa1111']],
    ['src/a.rs', 'A', 13, 1, ['bbb2222', 'aaa1111']],
    ['src/old.rs', 'D', 0, 9, ['bbb2222']],
  ]);
  assert.equal(filesHeadline(files, 2, 'Vandaag', 'nl'), 'Vandaag zijn 3 bestanden aangepast in 2 commits (1 nieuw, 1 verwijderd):');
  assert.equal(filesHeadline([], 0, 'Today', 'en'), 'Today no commit changed a file.');
});
