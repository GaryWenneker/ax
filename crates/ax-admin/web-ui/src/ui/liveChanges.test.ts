import { test } from 'node:test';
import assert from 'node:assert/strict';
import { isMeaningfulChange } from './liveChanges.ts';

test('only a real change of a shown value counts', () => {
  assert.equal(isMeaningfulChange('2.4M', '2.5M'), true);
  assert.equal(isMeaningfulChange('2.4M', ' 2.4M '), false);
  assert.equal(isMeaningfulChange('', '12'), false, 'a value appearing is a mount, not a change');
  assert.equal(isMeaningfulChange('12', ''), false);
  assert.equal(isMeaningfulChange(null, '3'), false);
});
