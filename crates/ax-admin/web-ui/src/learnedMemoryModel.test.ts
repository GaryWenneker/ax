import assert from 'node:assert/strict';
import { test } from 'node:test';
import { LEARNED_TOOL, LEARNED_VIEWS, learnedViewOf } from './learnedMemoryModel.ts';

test('there is one view per Learned memory page, each with a title and a line about it', () => {
  assert.equal(LEARNED_TOOL, 'ax_learned_memory');
  assert.deepEqual(LEARNED_VIEWS.map((v) => v.id), ['overview', 'knowledge', 'conflicts', 'datasets', 'training', 'evaluations']);
  for (const view of LEARNED_VIEWS) assert.ok(view.label && view.about, view.id);
  assert.equal(learnedViewOf('training')?.label, 'Training');
  assert.equal(learnedViewOf('models_and_approval'), undefined, 'a deferred section has no view');
});
