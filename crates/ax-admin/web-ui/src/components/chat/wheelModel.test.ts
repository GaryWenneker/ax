import assert from 'node:assert/strict';
import { test } from 'node:test';
import { composerWheel } from './wheelModel.ts';

test('the wheel over the composer scrolls the chat unless its text box can scroll that way', () => {
  assert.equal(composerWheel(100, null), 'chat');
  assert.equal(composerWheel(100, { scrollTop: 0, scrollHeight: 40, clientHeight: 40 }), 'chat');
  assert.equal(composerWheel(100, { scrollTop: 0, scrollHeight: 200, clientHeight: 80 }), 'composer');
  assert.equal(composerWheel(100, { scrollTop: 120, scrollHeight: 200, clientHeight: 80 }), 'chat');
  assert.equal(composerWheel(-100, { scrollTop: 0, scrollHeight: 200, clientHeight: 80 }), 'chat');
  assert.equal(composerWheel(-100, { scrollTop: 50, scrollHeight: 200, clientHeight: 80 }), 'composer');
  assert.equal(composerWheel(0, null), 'chat');
});
