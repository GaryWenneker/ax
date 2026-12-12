import assert from 'node:assert/strict';
import { test } from 'node:test';
import { parseNote, parseNoteList } from './projectMemoryModel.ts';

test('a list answer reads its notes', () => {
  const list = parseNoteList({ folder: '/p/.ax/memory', budgetChars: 6000, notes: [{ topic: 'release', description: 'How', updated: '2026-12-11', chars: 12 }, { topic: '' }] });
  assert.deepEqual(list, { folder: '/p/.ax/memory', budgetChars: 6000, notes: [{ topic: 'release', description: 'How', updated: '2026-12-11', chars: 12 }] });
  assert.equal(parseNoteList({ text: 'x' }), null);
});

test('a get answer reads the body', () => {
  assert.equal(parseNote({ note: { topic: 'release', description: '', updated: '', chars: 3, body: 'Run' } })?.body, 'Run');
  assert.equal(parseNote({}), null);
});

test('a preflight preview says why each note is in or out', async () => {
  const { parsePreflight, explainPicks, picksEvidenceText, budgetUse, filterNotes, indexChars } = await import('./projectMemoryModel.ts');
  const { checkAnswer } = await import('./groundedAnswer.ts');
  const p = parsePreflight({ block: '- admin-ui: x', budgetChars: 6000, picks: [
    { topic: 'admin-ui', score: 3, matched: ['admin', 'blade'], shown: true, reason: 'match', chars: 1180 },
    { topic: 'database', score: 1, matched: ['database'], shown: false, reason: 'over_budget', chars: 5400 },
    { topic: 'release-flow', score: 0, matched: [], shown: false, reason: 'no_match', chars: 90 },
    { topic: '', reason: 'match' },
  ] })!;
  assert.equal(p.picks.length, 3);
  assert.deepEqual(explainPicks(p.picks, 6000), [
    'admin-ui: shown, because the prompt says "admin", "blade" (1180 characters).',
    'database: left out, it matches "database" but its 5400 characters do not fit in the 6000 budget; the block names it so an agent can read it.',
    'release-flow: only its index line, no word of the prompt is in its topic or description.',
  ]);
  const evidence = picksEvidenceText('fix the admin blade', p.picks, 6000);
  const checked = checkAnswer('- admin-ui is shown because the prompt names the admin blade [1]\n- payments.md was also read [2]\n- release-flow is left out, no prompt word matches [3]', evidence, 'why', 'en');
  assert.equal(checked.text, '- admin-ui is shown because the prompt names the admin blade [1]\n- release-flow is left out, no prompt word matches [3]');
  assert.deepEqual(budgetUse(5400, 6000), { used: 5400, budget: 6000, share: 0.9, tone: 'warn' });
  assert.equal(budgetUse(7000, 6000).tone, 'over');
  const notes = [{ topic: 'admin-ui', description: 'AX Admin conventions', updated: '', chars: 1 }, { topic: 'release', description: 'How to ship', updated: '', chars: 1 }];
  assert.deepEqual(filterNotes(notes, 'admin conv').map((n) => n.topic), ['admin-ui']);
  assert.equal(indexChars(notes), '- admin-ui: AX Admin conventions\n- release: How to ship\n'.length);
});

test('ask the memory: a question gets the notes facts; an invented note is dropped', async () => {
  const { isNoteQuestion, noteFacts, noteEvidence } = await import('./projectMemoryModel.ts');
  const { checkAnswer } = await import('./groundedAnswer.ts');
  const { parseModelAnswer, validModelLines } = await import('./historyEvidence.ts');
  assert.equal(isNoteQuestion('hoe releasen we?'), true);
  assert.equal(isNoteQuestion('How do we ship a release'), true);
  assert.equal(isNoteQuestion('release'), false);
  assert.equal(isNoteQuestion('admin conventions'), false);
  const block = '- billing: Money rules\n- release-flow: How this project is released\n\n## release-flow\nRun the Release workflow by hand after CI is green.\n### Site\n- 2026-12-12: Publish the site after each release\n\nAlso about this prompt, not shown for size: billing.';
  const picks = [
    { topic: 'release-flow', score: 2, matched: ['release'], shown: true, reason: 'match' as const, chars: 120 },
    { topic: 'billing', score: 1, matched: ['release'], shown: false, reason: 'over_budget' as const, chars: 9000 },
  ];
  const facts = noteFacts(block, picks);
  assert.deepEqual(facts.map((f) => [f.n, f.topic, f.section, f.text]), [
    [1, 'release-flow', null, 'Run the Release workflow by hand after CI is green.'],
    [2, 'release-flow', 'Site', '2026-12-12: Publish the site after each release'],
  ]);
  const ev = noteEvidence('hoe releasen we?', facts);
  const model = 'Zo release je:\n- Draai de Release workflow met de hand als CI groen is [1]\n- Publiceer daarna de site [2]\n- Zie ook deploy-checklist.md voor de stappen [1]\n- Volg ook de note payments-flow-guide [1]';
  const checked = checkAnswer(model, ev.text, 'hoe releasen we?', 'nl');
  assert.equal(checked.dropped, 2);
  const lines = validModelLines(parseModelAnswer(checked.text, facts.length))!;
  assert.deepEqual(lines.filter((l) => l.bullet).map((l) => [l.text, l.cites]), [
    ['Draai de Release workflow met de hand als CI groen is', [1]],
    ['Publiceer daarna de site', [2]],
  ]);
  assert.equal(checkAnswer('- Iets [1]', noteEvidence('q', []).text, 'q', 'nl').empty, true);
});

test('ask the memory: language and the notes a question is about', async () => {
  const { questionLang, askedNotes } = await import('./projectMemoryModel.ts');
  assert.equal(questionLang('hoe releasen we?'), 'nl');
  assert.equal(questionLang('How do we release?'), 'en');
  const picks = [
    { topic: 'a', score: 1, matched: [], shown: false, reason: 'no_match' as const, chars: 1 },
    { topic: 'b', score: 3, matched: ['x'], shown: false, reason: 'over_budget' as const, chars: 1 },
    { topic: 'c', score: 1, matched: ['x'], shown: true, reason: 'match' as const, chars: 1 },
  ];
  assert.deepEqual(askedNotes(picks).map((p) => p.topic), ['c', 'b']);
});
