import assert from 'node:assert/strict';
import { test } from 'node:test';
import { parseServer, stopAsk, stopped } from './serverModel.ts';

test('L4: an ax_server status is read, and anything else is refused', () => {
  assert.deepEqual(parseServer({ canStop: true, projects: 2 }), { canStop: true, projects: 2 });
  assert.deepEqual(parseServer({ canStop: 'yes', projects: '2' }), { canStop: false, projects: 0 });
  assert.deepEqual(parseServer({ canStop: false }), { canStop: false, projects: 0 });
  for (const raw of [null, undefined, 'text', [], {}]) assert.equal(parseServer(raw), null);
});

test('L4: the question before a stop says who is cut off and that it does not come back', () => {
  assert.deepEqual(stopAsk('Alpha admin', 3), {
    title: 'Stop the server of Alpha admin?',
    message: 'The whole server stops, for all 3 projects it serves and for every connected agent. ax-admin loses this connection and cannot start the server again: somebody has to start it on the machine itself.',
    confirm: 'Stop the server',
  });
  assert.equal(stopAsk('Alpha admin', 1).message, 'The whole server stops, for every connected agent. ax-admin loses this connection and cannot start the server again: somebody has to start it on the machine itself.');
  assert.equal(stopAsk('Alpha admin', 0).message, stopAsk('Alpha admin', 1).message);
});

test('L4: only a real stop answer counts as stopped', () => {
  assert.equal(stopped({ stopping: true }), true);
  for (const raw of [{ stopping: 'true' }, { stopping: false }, {}, null, 'stopping']) assert.equal(stopped(raw), false);
});
