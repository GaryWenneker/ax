import assert from 'node:assert/strict';
import { test } from 'node:test';
import { holdNavigation, setLeaveGuard } from './leaveGuard.ts';

test('navigation is free without a guard and with a clean page', () => {
  setLeaveGuard(null);
  assert.equal(holdNavigation('#/tools'), false);
  const asked: string[] = [];
  setLeaveGuard({ dirty: () => false, ask: (t) => asked.push(t) });
  assert.equal(holdNavigation('#/tools'), false);
  assert.deepEqual(asked, []);
});

test('a dirty page holds the navigation and is told where the user wanted to go', () => {
  const asked: string[] = [];
  let dirty = true;
  setLeaveGuard({ dirty: () => dirty, ask: (t) => asked.push(t) });
  assert.equal(holdNavigation('#/tools'), true);
  assert.deepEqual(asked, ['#/tools']);
  dirty = false;
  assert.equal(holdNavigation('#/files'), false);
  setLeaveGuard(null);
  dirty = true;
  assert.equal(holdNavigation('#/files'), false);
  assert.deepEqual(asked, ['#/tools']);
});
