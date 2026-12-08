import assert from 'node:assert/strict';
import { test } from 'node:test';
import { ADMIN_LOG_ARGS, ADMIN_TOOL } from './adminLogModel.ts';

test('the admin log reads the log action of ax_admin, not the call log', () => {
  assert.equal(ADMIN_TOOL, 'ax_admin');
  assert.deepEqual(ADMIN_LOG_ARGS, { action: 'log' });
});
