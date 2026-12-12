import { test } from 'node:test';
import assert from 'node:assert/strict';
import { isTopicFollowUp, onlyLayoutWords, periodFollowUp } from './periodFollowUp.ts';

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

test('grouping and a shape combine; rows asked by name', () => {
  const g = periodFollowUp('geef mij gegroepeerd alle activiteiten qua functionaliteit in een tabel.', NOW)!;
  assert.deepEqual([g.layout, g.shape, g.period], ['groups', 'table', null]);
  assert.equal(periodFollowUp('group the work by feature as a table', NOW)!.shape, 'table');
  const c = periodFollowUp('toon de commits', NOW)!;
  assert.deepEqual([c.layout, c.only], ['list', 'commits']);
  assert.equal(periodFollowUp('show the chats of yesterday', NOW)!.only, 'chats');
});

test('a question of layout words only is about the period as a whole', () => {
  assert.equal(onlyLayoutWords(['gegroepeerd', 'alle', 'activiteiten', 'qua', 'functionaliteit', 'tabel']), true);
  assert.equal(onlyLayoutWords(['ledger', 'tabel']), false);
  assert.equal(onlyLayoutWords([]), true);
});

test('a topic follow-up is searched afresh; one that points back stays with the chat', () => {
  const topic = (q: string, words: string[]) => isTopicFollowUp(q, words, NOW);
  assert.equal(topic('kan je mij informatie geven over de animatie van de border', ['informatie', 'animatie', 'border']), true);
  assert.equal(topic('how does the focus lap work?', ['focus', 'lap', 'work']), true);
  assert.equal(topic('en wat was daarvan het belangrijkste?', ['belangrijkste']), false);
  assert.equal(topic('wat gebeurde er vandaag met de border?', ['border']), false);
  assert.equal(topic('toon dat in een tabel', ['tabel']), false);
  assert.equal(topic('welke bestanden heb ik gewijzigd?', ['bestanden', 'gewijzigd']), false);
  assert.equal(topic('wat deed je', []), false);
});
