import assert from 'node:assert/strict';
import { test } from 'node:test';
import { closeStep, discardQuestion } from './bladeModel.ts';

test('a blade closes at once without changes, asks with them, and waits while saving', () => {
  assert.equal(closeStep(false, false), 'close');
  assert.equal(closeStep(true, false), 'ask');
  assert.equal(closeStep(true, true), 'wait');
  assert.equal(closeStep(false, true), 'wait');
});

test('the discard question names what would be lost', () => {
  const ask = discardQuestion('the global rule no-secrets');
  assert.equal(ask.title, 'Discard unsaved changes?');
  assert.match(ask.message, /the global rule no-secrets are not saved/);
  assert.equal(ask.confirm, 'Discard');
  assert.equal(ask.cancel, 'Keep editing');
});
