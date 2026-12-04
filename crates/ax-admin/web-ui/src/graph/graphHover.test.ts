import assert from 'node:assert/strict';
import { test } from 'node:test';
import { SELECTION_BREATH_MS, SELECTION_LOCK_MS, SELECTION_ORBIT_MS, selectionLook } from './graphHover.ts';

test('the selection locks on once, then orbits and breathes for as long as it lasts', () => {
  assert.equal(selectionLook(0).lock, 1, 'starts wide');
  assert.equal(selectionLook(SELECTION_LOCK_MS).lock, 0, 'closed in after the lock-on');
  assert.equal(selectionLook(60_000).lock, 0, 'stays closed');
  const a = selectionLook(10 * SELECTION_ORBIT_MS + SELECTION_ORBIT_MS / 4).orbit;
  assert.ok(Math.abs(a - 0.25) < 1e-9, 'the orbit keeps looping long after the selection');
  assert.ok(selectionLook(SELECTION_BREATH_MS / 2).glow > 0.99, 'the glow peaks mid-breath');
  assert.ok(selectionLook(SELECTION_BREATH_MS).glow < 0.01, 'and rests at the end of it');
});

test('under reduced motion the selection holds still', () => {
  const early = selectionLook(10, true);
  const late = selectionLook(99_999, true);
  assert.deepEqual(early, late);
  assert.equal(early.lock, 0);
});
