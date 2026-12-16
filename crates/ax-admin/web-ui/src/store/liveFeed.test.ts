import { test } from 'node:test';
import assert from 'node:assert/strict';
import { parseChange, toolFollows } from './liveFeed.ts';

test('a change reaches the tools that show it, and never the heavy ones', () => {
  assert.equal(toolFollows('ax_logs', ['usage']), true);
  assert.equal(toolFollows('ax_logs', ['policy']), false);
  assert.equal(toolFollows('ax_rules', ['policy']), true);
  assert.equal(toolFollows('ax_history', ['history']), true);
  // New chats and turns land in usage.db, which reports `usage` (F-032).
  assert.equal(toolFollows('ax_history', ['usage']), true);
  assert.equal(toolFollows('ax_durable', ['usage']), false);
  assert.equal(toolFollows('ax_memory_manage', ['memory']), true);
  assert.equal(toolFollows('ax_explore', ['graph']), false, 'an exploration is read again only when asked');
  assert.equal(toolFollows('ax_search', ['graph']), false);
  assert.equal(toolFollows('ax_answer', ['usage']), true, 'the job list follows everything');
  assert.equal(toolFollows('ax_something_new', ['usage']), true, 'an unknown tool follows every topic');
});

test('change events are read defensively', () => {
  assert.deepEqual(parseChange('{"topics":["usage","history"],"at":1}'), ['usage', 'history']);
  assert.equal(parseChange('{"topics":[]}'), null);
  assert.equal(parseChange('nonsense'), null);
  assert.equal(parseChange('{"at":1}'), null);
});
