import assert from 'node:assert/strict';
import { test } from 'node:test';
import { holdNavigation, setLeaveGuard } from './leaveGuard.ts';

test('navigation is free without a guard and with a clean page', () => {
  setLeaveGuard(null);
  assert.equal(holdNavigation('system-settings', '#/tools'), false);
  const asked: string[] = [];
  setLeaveGuard({ page: 'system-settings', dirty: () => false, ask: (t) => asked.push(t) });
  assert.equal(holdNavigation('system-settings', '#/tools'), false);
  assert.deepEqual(asked, []);
});

test('a dirty page holds the navigation and is told where the user wanted to go', () => {
  const asked: string[] = [];
  let dirty = true;
  setLeaveGuard({ page: 'system-settings', dirty: () => dirty, ask: (t) => asked.push(t) });
  assert.equal(holdNavigation('system-settings', '#/tools'), true);
  assert.deepEqual(asked, ['#/tools']);
  dirty = false;
  assert.equal(holdNavigation('system-settings', '#/files'), false);
  setLeaveGuard(null);
  dirty = true;
  assert.equal(holdNavigation('system-settings', '#/files'), false);
  assert.deepEqual(asked, ['#/tools']);
});

test('a page that stays mounted in the background holds nothing between other pages', () => {
  const asked: string[] = [];
  setLeaveGuard({ page: 'system-settings', dirty: () => true, ask: (t) => asked.push(t) });
  assert.equal(holdNavigation('tools', '#/code/search'), false);
  assert.equal(holdNavigation('code-search', '#/system/settings'), false);
  assert.deepEqual(asked, []);
  setLeaveGuard(null);
});
