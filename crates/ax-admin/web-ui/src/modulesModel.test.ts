import assert from 'node:assert/strict';
import { test } from 'node:test';
import { MODULES_CHANGED, learnedMemoryModule, learnedMemoryOn, orchestrationNotBuiltIn, orchestrationOn } from './modulesModel.ts';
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

test('learnedMemoryOn reads status.modules', () => {
  // The answer of `ax_settings` `get` (P13 decision 1): the gate the knowledge code reads.
  const settings = (learnedMemory: unknown) => ({ settings: {}, schema: [], status: { modules: { orchestration: { enabled: false }, learnedMemory } } });
  assert.equal(learnedMemoryOn(settings({ enabled: true, reason: null, training: { enabled: false, reason: 'no trainer is configured' } })), true);
  assert.equal(learnedMemoryOn(settings({ enabled: false, reason: 'memoryProviders.enabled is off on this machine' })), false);
  // An older server, an error or anything else: not told, so the pages stay hidden.
  for (const raw of [null, undefined, 'on', [], {}, { status: null }, { status: { modules: null } }, { status: { modules: { orchestration: { enabled: true } } } },
    settings(null), settings({ enabled: 'yes' }), { modules: { learnedMemory: { enabled: true } } }, { learnedMemory: { enabled: true } }]) {
    assert.equal(learnedMemoryOn(raw), null, JSON.stringify(raw));
  }
  // An admin (who has ax_settings and always sees the tool) follows the answer; unknown is off.
  const admin = ['ax_settings', 'ax_learned_memory'];
  assert.equal(learnedMemoryModule(admin, settings({ enabled: true })), true);
  assert.equal(learnedMemoryModule(admin, settings({ enabled: false })), false);
  assert.equal(learnedMemoryModule(admin, null), false);
  // A reader is listed the tool only while learned memory is on.
  assert.equal(learnedMemoryModule(['ax_status', 'ax_learned_memory'], null), true);
  // No tool, no pages, whatever the settings say.
  assert.equal(learnedMemoryModule(['ax_settings'], settings({ enabled: true })), false);
});

test('the change event has one stable name', () => {
  assert.equal(MODULES_CHANGED, 'ax-admin:modules-changed');
});
