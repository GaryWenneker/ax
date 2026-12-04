import assert from 'node:assert/strict';
import { test } from 'node:test';
import { MODULES_CHANGED, orchestrationOn } from './modulesModel.ts';

test('the module answer of ax_orchestration is read, and anything else counts as unknown', () => {
  assert.equal(orchestrationOn({ module: { enabled: true, reason: null } }), true);
  assert.equal(orchestrationOn({ module: { enabled: false, reason: 'agent orchestration is off on this machine' } }), false);
  for (const raw of [null, undefined, 'on', [], {}, { module: null }, { module: { enabled: 'yes' } }, { enabled: true }]) {
    assert.equal(orchestrationOn(raw), null, JSON.stringify(raw));
  }
});

test('the change event has one stable name', () => {
  assert.equal(MODULES_CHANGED, 'ax-admin:modules-changed');
});
