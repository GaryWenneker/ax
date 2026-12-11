import assert from 'node:assert/strict';
import { test } from 'node:test';
import { parseNote, parseNoteList } from './projectMemoryModel.ts';

test('a list answer reads its notes', () => {
  const list = parseNoteList({ folder: '/p/.agents/memory', budgetChars: 6000, notes: [{ topic: 'release', description: 'How', updated: '2026-12-11', chars: 12 }, { topic: '' }] });
  assert.deepEqual(list, { folder: '/p/.agents/memory', budgetChars: 6000, notes: [{ topic: 'release', description: 'How', updated: '2026-12-11', chars: 12 }] });
  assert.equal(parseNoteList({ text: 'x' }), null);
});

test('a get answer reads the body', () => {
  assert.equal(parseNote({ note: { topic: 'release', description: '', updated: '', chars: 3, body: 'Run' } })?.body, 'Run');
  assert.equal(parseNote({}), null);
});
