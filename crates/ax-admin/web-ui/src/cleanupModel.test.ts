import { test } from 'node:test';
import assert from 'node:assert/strict';
import { cleanupFrom, forgetMessage, idleLine, weightLabel } from './cleanupModel.ts';

test('suggestions are read as the tool sends them, and bad rows are skipped', () => {
  const page = cleanupFrom({
    idleDays: 180,
    considered: 12,
    suggestions: [
      { id: 'm1', title: 'Old', memoryKind: 'decision', createdMs: 1, uses: 0, lastUsedMs: null, idleDays: 400, weight: 0.62 },
      { id: 'm2', title: 'Used once', memoryKind: 'note', createdMs: 1, uses: 1, lastUsedMs: 5, idleDays: 200, weight: 0.7 },
      { title: 'no id' },
      'junk',
    ],
  });
  assert.equal(page.considered, 12);
  assert.deepEqual(page.suggestions.map((s) => s.id), ['m1', 'm2']);
  assert.equal(cleanupFrom(null).suggestions.length, 0);
  assert.equal(cleanupFrom(undefined).idleDays, 180);
});

test('each suggestion says how long it was not consulted and what Forget does', () => {
  const [never, once] = cleanupFrom({ suggestions: [
    { id: 'a', title: 'A', uses: 0, lastUsedMs: null, idleDays: 400 },
    { id: 'b', title: 'B', uses: 1, lastUsedMs: 9, idleDays: 1 },
  ] }).suggestions;
  assert.equal(idleLine(never!), 'never consulted, made 400 days ago');
  assert.equal(idleLine(once!), 'last consulted 1 day ago, 1 use');
  assert.equal(weightLabel(0.615), '62%');
  assert.match(forgetMessage(never!), /^Never consulted, made 400 days ago\. The memory is removed/);
});
