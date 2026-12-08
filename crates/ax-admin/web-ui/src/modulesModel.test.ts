import assert from 'node:assert/strict';
import { test } from 'node:test';
import { MODULES_CHANGED, orchestrationNotBuiltIn, orchestrationOn } from './modulesModel.ts';
import { parseModule } from './settingsModel.ts';

test('the module answer of ax_orchestration is read, and anything else counts as unknown', () => {
  assert.equal(orchestrationOn({ module: { enabled: true, reason: null } }), true);
  assert.equal(orchestrationOn({ module: { enabled: false, reason: 'agent orchestration is off on this machine' } }), false);
  for (const raw of [null, undefined, 'on', [], {}, { module: null }, { module: { enabled: 'yes' } }, { enabled: true }]) {
    assert.equal(orchestrationOn(raw), null, JSON.stringify(raw));
  }
});

test('a server without ax_orchestration that says so is one without the module built in', () => {
  // The answer of `ax_settings` of a build without the `orchestration` feature.
  const without = parseModule({ builtIn: false, enabled: false, reason: 'agent orchestration is not built in to this ax', maxConcurrency: 0, notes: [] });
  assert.equal(without?.builtIn, false);
  assert.equal(orchestrationNotBuiltIn(['ax_settings', 'ax_status'], without), true);
  // A build with it: the tool is listed, or the settings say it is built in.
  const withModule = parseModule({ builtIn: true, enabled: false, reason: 'agent orchestration is off on this machine', maxConcurrency: 1, notes: [] });
  assert.equal(withModule?.builtIn, undefined);
  assert.equal(orchestrationNotBuiltIn(['ax_settings', 'ax_orchestration'], withModule), false);
  assert.equal(orchestrationNotBuiltIn(['ax_settings'], withModule), false);
  // An older server, or a credential without the settings tool: not told.
  assert.equal(orchestrationNotBuiltIn(['ax_settings'], parseModule({ enabled: false })), false);
  assert.equal(orchestrationNotBuiltIn(['ax_status'], null), false);
});

test('the change event has one stable name', () => {
  assert.equal(MODULES_CHANGED, 'ax-admin:modules-changed');
});
