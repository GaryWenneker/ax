import { test } from 'node:test';
import assert from 'node:assert/strict';
import { periodFollowUp } from './periodFollowUp.ts';

const NOW = new Date('2026-12-12T12:00:00').getTime();
const ask = (q: string) => {
  const r = periodFollowUp(q, NOW);
  return r && { period: r.period?.label ?? null, files: r.files, layout: r.layout };
};

test('a period and a table at once (Dutch)', () => {
  assert.deepEqual(ask('nee, ik bedoel dat van vandaag moet in een tabel getoond worden'), { period: 'Today', files: false, layout: 'table' });
  assert.deepEqual(ask('toon dat van vandaag in een tabel.'), { period: 'Today', files: false, layout: 'table' });
});

test('files of a period as a tree, and a period grouped by feature', () => {
  assert.deepEqual(ask('laat de bestanden van vandaag als boom zien'), { period: 'Today', files: true, layout: 'tree' });
  assert.deepEqual(ask('groepeer vandaag per functionaliteit'), { period: 'Today', files: false, layout: 'groups' });
});

test('the same in English', () => {
  assert.deepEqual(ask("show today's work as a table"), { period: 'Today', files: false, layout: 'table' });
  assert.deepEqual(ask('show the files of yesterday as a tree'), { period: 'Yesterday', files: true, layout: 'tree' });
  assert.deepEqual(ask('group today by feature'), { period: 'Today', files: false, layout: 'groups' });
  assert.deepEqual(ask('this week as a list'), { period: 'This week', files: false, layout: 'list' });
});

test('a layout without a period keeps the chat period; a period without a layout is no layout ask', () => {
  assert.deepEqual(ask('zet het in een tabel'), { period: null, files: false, layout: 'table' });
  assert.equal(ask('wat gebeurde er vandaag?'), null);
  assert.equal(ask('what happened today?'), null);
});
