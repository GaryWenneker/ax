import assert from 'node:assert/strict';
import { test } from 'node:test';
import { answerIntro, answerItems, cleanSnippet, evidenceForModel, gatherEvidence, nearDuplicate, parseModelAnswer, searchTerms, shorten, termHits, topicOf } from './historyEvidence.ts';
import type { HistoryAnswer, MemoryHit } from './historyModel.ts';

const GARY = 'kan je mij in een lijstje opsommen wat je met betrekking tot geheugenopslag allemaal in het verleden al gedaan hebt';
const day = (d: string) => Date.parse(`${d}T10:00:00Z`);

test('the topic of a question leaves the frame out and adds related words', () => {
  const t = topicOf(GARY);
  assert.deepEqual(t.words, ['geheugenopslag']);
  assert.deepEqual(searchTerms(t), ['memory', 'storage', 'geheugenopslag', 'vault']);
  assert.ok(t.terms.includes('remember') && t.terms.includes('engram'));
  assert.deepEqual(topicOf('What did we change in the login flow last week?').words, ['change', 'login', 'flow']);
  assert.equal(topicOf('wat heb ik gisteren gedaan').words.length, 0);
});

test('terms match words and word starts, not the middle of words', () => {
  assert.equal(termHits('Memories are stored in the vault', ['memory', 'vault']), 2);
  assert.equal(termHits('commemorate', ['memory']), 0);
  assert.equal(termHits('Project memory: .ax/memory notes', ['memory']), 1);
});

test('near duplicates and readable lines', () => {
  assert.ok(nearDuplicate('Ja (close the old threads and take global policy CC s…)', 'Ja (close the old threads and take global policy CC screen + CLI into the batch)'));
  assert.ok(!nearDuplicate('Store turns in the vault', 'Recall memories by meaning'));
  assert.equal(cleanSnippet('amelijk betekenen dat je wel zou'), 'Betekenen dat je wel zou');
  assert.equal(shorten('Ja (close the old threads and take global policy CC s…)'), 'Ja (close the old threads and take global policy CC…');
  const long = 'Stored every agent turn as a memory in the vault so that History can find it later, and it is searchable by meaning as well as by its words today';
  const cut = shorten(long, 60);
  assert.ok(cut.length <= 61 && cut.endsWith('…') && !/\s…$/.test(cut), cut);
  assert.ok(long.startsWith(cut.slice(0, -1)), 'cut at a word');
  assert.equal(shorten('First sentence is here and long enough. Second one goes on and on.', 50), 'First sentence is here and long enough.');
});

test('evidence: relevant, deduplicated, numbered, with refs; the answer cites it', () => {
  const search: HistoryAnswer = {
    kind: 'search',
    entries: [
      { atMs: day('2026-12-10'), kind: 'turn', id: 'turn-1', title: 'make turns memories', outcome: 'Stored every agent turn as a memory in the vault. Tests added.', files: ['crates/ax-memory/src/turns.rs'], commits: ['abc1234'] },
      { atMs: day('2026-12-10'), kind: 'commit', id: 'abc1234', title: 'Memory: store agent turns in the vault (#564)', outcome: null, files: ['crates/ax-memory/src/turns.rs'], commits: [] },
      { atMs: day('2026-12-09'), kind: 'commit', id: 'def5678', title: 'Recall: find memories by meaning', outcome: null, files: [], commits: [] },
      { atMs: day('2026-12-11'), kind: 'turn', id: 'turn-2', title: 'Ja (close the old threads)', outcome: 'Closed the old threads.', files: [], commits: [] },
    ],
    chats: [
      { atMs: day('2026-12-11'), project: '/p', session: 's1', kind: 'user', snippet: 'amelijk betekenen dat je wel zou moeten kunnen vinden wat er allemaal gedaan is' },
      { atMs: day('2026-12-11'), project: '/p', session: 's1', kind: 'user', snippet: 'the vault memory should keep project memory under .ax/memory' },
    ],
  };
  const second: HistoryAnswer = { kind: 'search', entries: [search.entries[1]!], chats: [] };
  const memories: MemoryHit[] = [
    { id: 'm1', kind: 'decision', title: 'Project memory lives in .ax/memory', excerpt: 'Notes per person', createdAt: day('2026-12-08'), byMeaning: true },
  ];
  const topic = topicOf(GARY);
  const ev = gatherEvidence(topic, [search, second], memories, 'git@github.com:acme/ax.git');
  // The "close the old threads" turn and the off-topic chat are left out; the commit is there once.
  assert.ok(!ev.some((e) => e.title.includes('close the old threads')), JSON.stringify(ev.map((e) => e.title)));
  assert.ok(!ev.some((e) => e.title.includes('Betekenen')));
  assert.equal(ev.filter((e) => e.id === 'abc1234').length, 1);
  assert.deepEqual(ev.map((e) => e.n), ev.map((_, i) => i + 1));
  const commit = ev.find((e) => e.id === 'abc1234')!;
  assert.deepEqual(commit.refs.map((r) => r.url), ['https://github.com/acme/ax/issues/564']);

  const items = answerItems(ev);
  const turnItem = items.find((i) => i.text.startsWith('Stored every agent turn'))!;
  assert.equal(turnItem.text, 'Stored every agent turn as a memory in the vault.');
  assert.deepEqual(turnItem.cites.sort(), [ev.find((e) => e.id === 'turn-1')!.n, commit.n].sort());
  assert.ok(items.every((i) => !/\S…$/.test(i.text) || i.text.length > 20));
  assert.equal(answerIntro(topic, items, 'nl'), 'Dit is wat er over geheugenopslag gedaan is, met de bronnen erbij:');
  assert.match(answerIntro(topic, [], 'en'), /^I found nothing about geheugenopslag/);

  const model = evidenceForModel(topic, ev) as { topic: string; evidence: { n: number; title: string }[] };
  assert.equal(model.topic, 'geheugenopslag');
  assert.equal(model.evidence[0]!.n, 1);
});

test('the model answer is read as bullets with citations', () => {
  const lines = parseModelAnswer('Dit is gedaan:\n- Turns opgeslagen in de vault [1][2]\n- Zoeken op betekenis [3, 9]\n', 3)!;
  assert.deepEqual(lines, [
    { bullet: false, text: 'Dit is gedaan:', cites: [] },
    { bullet: true, text: 'Turns opgeslagen in de vault', cites: [1, 2] },
    { bullet: true, text: 'Zoeken op betekenis', cites: [3] },
  ]);
  assert.equal(parseModelAnswer('Just a paragraph [1].', 3), null);
});

test('result lists: period, clean titles, candidates last, relevance', async () => {
  const { rankMemories, rankChats, cleanTitle } = await import('./historyEvidence.ts');
  const topic = topicOf('wat deden we met geheugenopslag');
  const m = (id: string, title: string, createdAt: number | null, kind = 'decision') => ({ id, kind, title, excerpt: '', createdAt, byMeaning: false });
  const list = rankMemories([
    m('old', 'Memory: vault notes', day('2026-11-01')),
    m('cand', 'Candidate: keep memory per person', day('2026-12-11')),
    m('relay', '<relay from="x" session="y">', day('2026-12-11'), 'turn'),
    m('relay2', '<project_claude_message id="1">Store memory in vault</project_claude_message>', day('2026-12-11'), 'turn'),
    m('other', 'Obsidian link https://x', day('2026-12-11')),
    m('mem', 'Vault keeps memory', day('2026-12-11')),
  ], topic, day('2026-12-11') - 36e6, day('2026-12-11') + 36e6);
  assert.deepEqual(list.map((x) => x.id), ['relay2', 'mem', 'other', 'cand']);
  assert.equal(list[0]!.title, 'Store memory in vault');
  assert.equal(cleanTitle('<relay from="x">'), null);
  const chats = rankChats([
    { atMs: day('2026-12-11'), project: '/p', session: 's', kind: 'user', snippet: 'unrelated words here' },
    { atMs: day('2026-12-11'), project: '/p', session: 's', kind: 'user', snippet: 'Put the memory in the vault' },
    { atMs: day('2026-12-01'), project: '/p', session: 's', kind: 'user', snippet: 'memory long ago' },
  ], topic, day('2026-12-11') - 36e6, null);
  assert.deepEqual(chats.map((c) => c.snippet), ['Put the memory in the vault', 'Words here']);
});

test('model lines without a citation are dropped; numbers in prose are not trusted', async () => {
  const { validModelLines, overviewEvidence } = await import('./historyEvidence.ts');
  const lines = parseModelAnswer('Vandaag is er 10.5 uur gewerkt.\n- documentatie\n- PHP code\n- Vault opgeslagen [2]', 3);
  assert.deepEqual(validModelLines(lines), [{ bullet: true, text: 'Vault opgeslagen', cites: [2] }]);
  assert.equal(validModelLines(parseModelAnswer('- documentatie\n- PHP code', 3)), null);
  const ok = validModelLines(parseModelAnswer('Dit is gedaan:\n- a [1]', 1))!;
  assert.equal(ok[0]!.text, 'Dit is gedaan:');

  const days = [{ day: '2026-12-11', requests: 2, commits: [{ atMs: day('2026-12-11'), hash: 'abc1234', subject: 'Vault: keep engrams (#7)', folder: '/p' }], chats: [
    { project: '/p', session: 's1', title: null, agent: 'claude', sourceDir: null, turns: [{ atMs: day('2026-12-11'), turn: 't', request: '<relay from="x">Fix the vault</relay>', answer: 'Fixed the vault.' }] },
  ] }];
  const ev = overviewEvidence(days, 'git@github.com:a/b.git');
  assert.deepEqual(ev.map((e) => [e.n, e.kind, e.title]), [[1, 'chat', 'Fix the vault'], [2, 'commit', 'Vault: keep engrams (#7)']]);
  assert.equal(ev[1]!.refs[0]!.url, 'https://github.com/a/b/issues/7');
});
