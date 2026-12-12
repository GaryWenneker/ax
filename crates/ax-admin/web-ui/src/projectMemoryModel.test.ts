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
