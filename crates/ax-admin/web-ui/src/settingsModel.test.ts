import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  renameAsk, moduleOffAsk, parseModule, touchesModules,
  isEditable, learnedBanner, parseLearnedMemory, readOnlyReason, readOnlyText, rowNotes, PROVIDER_LAYER, SWITCH_ON_HINT,
  changedKeys, check, errorDetail, errorKey, isVisible, matches, parseSettings, payload, problems, sectionsOf, unsavedLabel,
  type SettingDef,
} from './settingsModel.ts';

const ANSWER = {
  text: '4 settings',
  settings: { 'ui.verbose_mcp': true, 'context.budgetTokens': null, 'remote.provider': 'github', 'remote.azure_devops.org': '' },
  schema: [
    { key: 'ui.verbose_mcp', group: 'agent', label: 'MCP output', description: 'Traces of every call.', type: 'boolean', default: true },
    { key: 'context.budgetTokens', group: 'agent', label: 'Context budget', description: 'Most tokens.', type: 'integer', default: null, min: 1000, max: 64000, nullable: true },
    { key: 'remote.provider', group: 'provider', label: 'PR provider', description: 'Where ship opens pull requests.', type: 'enum', default: 'azure_devops', options: [{ value: 'azure_devops', label: 'Azure DevOps' }, { value: 'github', label: 'GitHub' }] },
    { key: 'remote.azure_devops.org', group: 'provider', label: 'Organization', description: 'Azure DevOps organization slug.', type: 'string', default: '', when: { key: 'remote.provider', equals: 'azure_devops' } },
  ],
  status: { embeddings: { backend: 'hash', model: 'hash-v1' } },
};

const data = () => {
  const parsed = parseSettings(ANSWER);
  assert.ok(parsed);
  return parsed;
};
/** `def` without the named optional fields. */
const without = (source: SettingDef, ...fields: (keyof SettingDef)[]): SettingDef => {
  const copy: Record<string, unknown> = { ...source };
  for (const field of fields) delete copy[field];
  return copy as unknown as SettingDef;
};
const def = (key: string): SettingDef => {
  const found = data().schema.find((d) => d.key === key);
  assert.ok(found, key);
  return found;
};

test('an ax_settings answer is read with its schema, values and status', () => {
  const parsed = data();
  assert.equal(parsed.schema.length, 4);
  assert.deepEqual(parsed.settings, ANSWER.settings);
  assert.deepEqual(parsed.embeddings, { backend: 'hash', model: 'hash-v1' });
  assert.deepEqual(parsed.warnings, []);
  assert.deepEqual(def('context.budgetTokens'), { key: 'context.budgetTokens', group: 'agent', label: 'Context budget', description: 'Most tokens.', type: 'integer', default: null, min: 1000, max: 64000, nullable: true });
  assert.deepEqual(def('remote.azure_devops.org').when, { key: 'remote.provider', equals: 'azure_devops' });
  assert.equal(def('remote.provider').options?.length, 2);
});

test('anything that is not an ax_settings answer is refused', () => {
  for (const raw of [null, undefined, 'text', [], {}, { settings: {} }, { schema: [] }, { settings: [], schema: [] }, { settings: {}, schema: {} }]) {
    assert.equal(parseSettings(raw), null);
  }
});

test('a malformed row is dropped and a missing or odd value falls back to the default', () => {
  const parsed = parseSettings({
    settings: { a: { nested: 1 }, c: 'kept' },
    schema: [
      { key: 'a', type: 'string', default: 'dflt' },
      { key: '', type: 'string', default: '' },
      { key: 'b', type: 'colour', default: '' },
      { key: 'd', type: 'string', default: { no: 1 } },
      'nonsense',
      { key: 'c', type: 'string', default: '', group: 'ship', options: 'x', when: { key: '', equals: 1 } },
      { key: 'e', type: 'boolean', default: false },
    ],
    warnings: ['ship.toml is not valid', 7],
    status: { embeddings: 'no' },
  });
  assert.ok(parsed);
  assert.deepEqual(parsed.schema.map((d) => d.key), ['a', 'c', 'e']);
  assert.deepEqual(parsed.settings, { a: 'dflt', c: 'kept', e: false });
  assert.deepEqual(parsed.schema[0], { key: 'a', group: 'other', label: 'a', description: '', type: 'string', default: 'dflt' });
  assert.equal(parsed.schema[1]?.when, undefined);
  assert.equal(parsed.schema[1]?.options, undefined);
  assert.deepEqual(parsed.warnings, ['ship.toml is not valid']);
  assert.equal(parsed.embeddings, null);
});

test('sections follow the fixed order, skip empty ones and collect unknown groups under Other', () => {
  const schema = [...data().schema, { ...def('ui.verbose_mcp'), key: 'x.new', group: 'future' }];
  const sections = sectionsOf(schema);
  assert.deepEqual(sections.map((s) => s.section.id), ['agent', 'provider', 'other']);
  assert.deepEqual(sections[0]?.defs.map((d) => d.key), ['ui.verbose_mcp', 'context.budgetTokens']);
  assert.deepEqual(sections[2]?.defs.map((d) => d.key), ['x.new']);
  assert.deepEqual(sectionsOf([]), []);
});

test('a dependent row shows only while its condition holds', () => {
  const org = def('remote.azure_devops.org');
  assert.equal(isVisible(org, { 'remote.provider': 'azure_devops' }), true);
  assert.equal(isVisible(org, { 'remote.provider': 'github' }), false);
  assert.equal(isVisible(org, {}), false);
  assert.equal(isVisible(def('remote.provider'), {}), true);
});

test('the filter matches label, description and key, and needs every word', () => {
  const budget = def('context.budgetTokens');
  assert.equal(matches(budget, ''), true);
  assert.equal(matches(budget, '   '), true);
  assert.equal(matches(budget, 'BUDGET'), true);
  assert.equal(matches(budget, 'most tokens'), true);
  assert.equal(matches(budget, 'context.budget'), true);
  assert.equal(matches(budget, 'budget provider'), false);
  assert.equal(matches(budget, 'branch'), false);
});

test('only changed keys are reported and sent, in schema order', () => {
  const { schema, settings } = data();
  assert.deepEqual(changedKeys(schema, settings, settings), []);
  assert.deepEqual(payload(schema, settings, settings), {});
  const draft = { ...settings, 'remote.provider': 'azure_devops', 'ui.verbose_mcp': false, 'context.budgetTokens': 8000 };
  assert.deepEqual(changedKeys(schema, settings, draft), ['ui.verbose_mcp', 'context.budgetTokens', 'remote.provider']);
  assert.deepEqual(payload(schema, settings, draft), { 'ui.verbose_mcp': false, 'context.budgetTokens': 8000, 'remote.provider': 'azure_devops' });
  // Clearing a number sends null, not nothing.
  const cleared = payload(schema, { ...settings, 'context.budgetTokens': 8000 }, settings);
  assert.deepEqual(cleared, { 'context.budgetTokens': null });
  assert.equal(unsavedLabel(1), '1 unsaved change');
  assert.equal(unsavedLabel(3), '3 unsaved changes');
});

test('obvious mistakes are caught before the request', () => {
  const budget = def('context.budgetTokens');
  for (const good of [null, 1000, 64000, 8000]) assert.equal(check(budget, good), null, String(good));
  assert.equal(check(budget, 999), 'Enter a number from 1000 to 64000.');
  assert.equal(check(budget, 64001), 'Enter a number from 1000 to 64000.');
  assert.equal(check(budget, 8000.5), 'Enter a whole number.');
  assert.equal(check(budget, '8000'), 'Enter a whole number.');
  assert.equal(check(without(budget, 'nullable'), null), 'Enter a number.');
  assert.equal(check(without(budget, 'min', 'max'), -5), null);

  assert.equal(check(def('ui.verbose_mcp'), false), null);
  assert.equal(check(def('ui.verbose_mcp'), 'yes'), 'Choose on or off.');
  assert.equal(check(def('remote.provider'), 'github'), null);
  assert.equal(check(def('remote.provider'), 'gitlab'), 'Choose one of the listed values.');
  assert.equal(check(without(def('remote.provider'), 'options'), 'github'), 'Choose one of the listed values.');

  const org = def('remote.azure_devops.org');
  assert.equal(check(org, ''), null);
  assert.equal(check(org, 'x'.repeat(200)), null);
  assert.equal(check(org, 'x'.repeat(201)), 'Use at most 200 characters.');
  assert.equal(check(org, 3), 'Enter text.');

  const env: SettingDef = { ...org, type: 'envName' };
  for (const good of ['AZDO_PAT', '_x9', ' PAT ', 'x'.repeat(64)]) assert.equal(check(env, good), null, good);
  for (const bad of ['', 'my pat', '1PAT', 'A=B', 'x'.repeat(65), null]) assert.ok(check(env, bad)?.includes('name of the variable'), String(bad));

  const zone: SettingDef = { ...org, type: 'timezone' };
  for (const good of ['', 'UTC', 'Europe/Amsterdam', 'America/Argentina/Buenos_Aires', 'Etc/GMT+5']) assert.equal(check(zone, good), null, good);
  for (const bad of ['Europe', 'Not A Zone', '9x/Y', 'a/b/c/d', 'Europe/', 5]) assert.ok(check(zone, bad)?.includes('Europe/Amsterdam'), String(bad));
});

test('problems cover changed, visible rows only', () => {
  const { schema, settings } = data();
  // Unchanged values are never blamed, even when the server holds something odd.
  assert.deepEqual(problems(schema, { ...settings, 'context.budgetTokens': 5 }, { ...settings, 'context.budgetTokens': 5 }), {});
  assert.deepEqual(problems(schema, settings, { ...settings, 'context.budgetTokens': 5 }), { 'context.budgetTokens': 'Enter a number from 1000 to 64000.' });
  // Hidden while the provider is GitHub.
  const long = 'x'.repeat(300);
  assert.deepEqual(problems(schema, settings, { ...settings, 'remote.azure_devops.org': long }), {});
  assert.deepEqual(
    problems(schema, settings, { ...settings, 'remote.provider': 'azure_devops', 'remote.azure_devops.org': long }),
    { 'remote.azure_devops.org': 'Use at most 200 characters.' },
  );
});

test('a server error is matched to the setting it names', () => {
  const { schema } = data();
  assert.equal(errorKey('remote.provider must be one of: azure_devops, github', schema), 'remote.provider');
  assert.equal(errorKey('remote.azure_devops.org must be text', schema), 'remote.azure_devops.org');
  assert.equal(errorKey('unknown setting "x"', schema), null);
  assert.equal(errorKey('remote.providers must be', schema), null);
  const nested = [{ ...def('remote.provider'), key: 'a' }, { ...def('remote.provider'), key: 'a b' }];
  assert.equal(errorKey('a b must be text', nested), 'a b');
});

test('a server error keeps its meaning when the transport puts words in front of it', () => {
  const { schema } = data();
  const wrapped = 'Tool error: remote.provider must be one of: azure_devops, github';
  assert.equal(errorKey(wrapped, schema), 'remote.provider');
  assert.equal(errorDetail(wrapped, 'remote.provider'), 'Must be one of: azure_devops, github');
  assert.equal(errorDetail('remote.provider must be text', 'remote.provider'), 'Must be text');
  assert.equal(errorDetail('something else', 'remote.provider'), 'something else');
});

// Slice D
const WITH_D = {
  ...ANSWER,
  settings: { ...ANSWER.settings, 'ship.web_port': 7070, 'ship.git_roots': 'api\nweb' },
  schema: [
    ...ANSWER.schema,
    { key: 'ship.web_port', group: 'command-center', label: 'Dashboard port', description: 'Local port.', type: 'integer', default: 7070, min: 1, max: 65535 },
    { key: 'ship.git_roots', group: 'command-center', label: 'Git repositories', description: 'Found folders.', type: 'text', default: '', readOnly: true },
  ],
  status: { ...ANSWER.status, remote: { public_url: 'https://ax.example.com', project: 'alpha', project_url: 'https://ax.example.com/projects/alpha/mcp', sign_in: { built_in: false, provider: 'login.example.com' }, replication: true } },
};

test('D2: the Command Center rows are read, in their own section before Other', () => {
  const parsed = parseSettings(WITH_D);
  assert.ok(parsed);
  assert.equal(parsed.schema.length, 6);
  assert.equal(parsed.settings['ship.git_roots'], 'api\nweb');
  const roots = parsed.schema.find((d) => d.key === 'ship.git_roots');
  assert.equal(roots?.type, 'text');
  assert.equal(roots?.readOnly, true);
  assert.equal(parsed.schema.find((d) => d.key === 'ship.web_port')?.readOnly, undefined);
  assert.deepEqual(sectionsOf(parsed.schema).map((s) => s.section.id), ['agent', 'provider', 'command-center']);
  // Truthy is not true.
  const loose = parseSettings({ ...WITH_D, schema: WITH_D.schema.map((d) => (d.key === 'ship.web_port' ? { ...d, readOnly: 'yes' } : d)) });
  assert.equal(loose?.schema.find((d) => d.key === 'ship.web_port')?.readOnly, undefined);
});

test('D2: a read-only row is never changed, sent or checked', () => {
  const parsed = parseSettings(WITH_D);
  assert.ok(parsed);
  const draft = { ...parsed.settings, 'ship.git_roots': 'other', 'ship.web_port': 8080 };
  assert.deepEqual(changedKeys(parsed.schema, parsed.settings, draft), ['ship.web_port']);
  assert.deepEqual(payload(parsed.schema, parsed.settings, draft), { 'ship.web_port': 8080 });
  assert.deepEqual(problems(parsed.schema, parsed.settings, draft), {});
});

test('D2: the dashboard port is checked against its bounds', () => {
  const parsed = parseSettings(WITH_D);
  const port = parsed?.schema.find((d) => d.key === 'ship.web_port');
  assert.ok(port);
  for (const good of [1, 7070, 65535]) assert.equal(check(port, good), null);
  for (const bad of [0, 65536, -1]) assert.equal(check(port, bad), 'Enter a number from 1 to 65535.');
  assert.equal(check(port, 70.5), 'Enter a whole number.');
  assert.equal(check(port, null), 'Enter a number.');
});

test('D4: what the server says about itself is read, and nothing else is', () => {
  assert.deepEqual(parseSettings(WITH_D)?.remote, { publicUrl: 'https://ax.example.com', project: 'alpha', projectUrl: 'https://ax.example.com/projects/alpha/mcp', signIn: 'login.example.com', replication: true });
  assert.equal(parseSettings(ANSWER)?.remote, null, 'a local or older server reports none');
  const builtIn = parseSettings({ ...WITH_D, status: { remote: { ...WITH_D.status.remote, sign_in: { built_in: true }, replication: 'yes', api_keys: ['secret'] } } });
  assert.deepEqual(builtIn?.remote, { publicUrl: 'https://ax.example.com', project: 'alpha', projectUrl: 'https://ax.example.com/projects/alpha/mcp', signIn: 'Built-in sign-in of this server', replication: false });
  for (const odd of [7, 'text', [], { public_url: 7 }, {}]) {
    assert.equal(parseSettings({ ...WITH_D, status: { remote: odd } })?.remote, null);
  }
  const noProvider = parseSettings({ ...WITH_D, status: { remote: { ...WITH_D.status.remote, sign_in: { built_in: false, provider: null } } } });
  assert.equal(noProvider?.remote?.signIn, 'An external sign-in provider');
});

test('L2: saving another rules folder name asks first and says the folder moves', () => {
  assert.deepEqual(renameAsk('Alpha admin', { 'policy.agentsDir': '.agents', a: 1 }, { 'policy.agentsDir': 'team-rules', a: 2 }), {
    title: 'Move the rules folder of Alpha admin?',
    message: 'The folder .agents on the server machine is renamed to team-rules, with every rule and skill in it.',
    confirm: 'Save and move',
  });
  // An empty name is the default again.
  assert.equal(renameAsk('Alpha admin', { 'policy.agentsDir': 'old' }, { 'policy.agentsDir': '  ' })?.message, 'The folder old on the server machine is renamed to .agents, with every rule and skill in it.');
  // Nothing to ask when the name does not change, or the setting is not there.
  assert.equal(renameAsk('Alpha admin', { 'policy.agentsDir': '.agents' }, { 'policy.agentsDir': '.agents' }), null);
  assert.equal(renameAsk('Alpha admin', { 'policy.agentsDir': '.agents' }, { 'policy.agentsDir': ' .agents ' }), null);
  assert.equal(renameAsk('Alpha admin', { a: 1 }, { a: 2 }), null);
});

// Optional modules (agent-orchestration-overhaul SPEC-02).

const MODULE_ANSWER = {
  text: '3 settings',
  settings: { 'orchestration.enabled': false, 'orchestration.defaultMaxCostUsd': null, 'orchestration.maxConcurrency': 2 },
  schema: [
    { key: 'orchestration.enabled', group: 'modules', label: 'Agent orchestration', description: 'Master switch.', type: 'boolean', default: false, scope: 'machine' },
    { key: 'orchestration.defaultMaxCostUsd', group: 'modules', label: 'Default cost limit per run', description: 'Reserved.', type: 'number', default: null, min: 0.01, max: 100000, nullable: true, unit: 'USD', initial: 1, scope: 'machine' },
    { key: 'orchestration.maxConcurrency', group: 'modules', label: 'Maximum concurrent runs', description: 'Most runs.', type: 'integer', default: 1, min: 1, max: 32, unit: 'runs', scope: 'machine' },
  ],
  status: { modules: { orchestration: { enabled: false, reason: 'agent orchestration is off on this machine', maxConcurrency: 2, notes: ['orchestration.defaultRuntime names no runtime ax can execute; the default is used'] } } },
};

test('module rows keep their unit, initial value and scope, and the module state is read', () => {
  const parsed = parseSettings(MODULE_ANSWER);
  assert.ok(parsed);
  const cost = parsed.schema.find((d) => d.key === 'orchestration.defaultMaxCostUsd');
  assert.equal(cost?.type, 'number');
  assert.equal(cost?.unit, 'USD');
  assert.equal(cost?.initial, 1);
  assert.equal(cost?.scope, 'machine');
  assert.deepEqual(parsed.modules.orchestration, {
    enabled: false,
    reason: 'agent orchestration is off on this machine',
    maxConcurrency: 2,
    notes: ['orchestration.defaultRuntime names no runtime ax can execute; the default is used'],
  });
  assert.deepEqual(sectionsOf(parsed.schema).map((s) => s.section.label), ['Optional modules']);
  // An older server sends no module state.
  assert.equal(parseSettings({ settings: {}, schema: [] })?.modules.orchestration, null);
  assert.equal(parseModule({ enabled: 'yes' }), null);
});

test('a money value may have cents and stays within its bounds', () => {
  const cost = parseSettings(MODULE_ANSWER)?.schema.find((d) => d.key === 'orchestration.defaultMaxCostUsd') as SettingDef;
  assert.equal(check(cost, 2.5), null);
  assert.equal(check(cost, null), null);
  assert.ok(check(cost, 0));
  assert.ok(check(cost, 100001));
  assert.ok(check(cost, Number.NaN));
});

test('switching the module off asks first; other saves do not', () => {
  const ask = moduleOffAsk('prod', { 'orchestration.enabled': true }, { 'orchestration.enabled': false });
  assert.ok(ask);
  assert.match(ask.title, /Switch Agent orchestration off on prod/);
  assert.match(ask.message, /stopped/);
  assert.match(ask.message, /kept/);
  assert.equal(moduleOffAsk('prod', { 'orchestration.enabled': false }, { 'orchestration.enabled': true }), null);
  assert.equal(moduleOffAsk('prod', { 'orchestration.enabled': true }, { 'orchestration.enabled': true }), null);
  assert.equal(moduleOffAsk('prod', {}, {}), null);
  const project = moduleOffAsk('prod', { 'orchestration.enabled': true, 'orchestration.project.enabled': true }, { 'orchestration.enabled': true, 'orchestration.project.enabled': false });
  assert.match(project?.title ?? '', /for this project on prod/);
  assert.equal(moduleOffAsk('prod', { 'orchestration.project.enabled': false }, { 'orchestration.project.enabled': true }), null);
});

test('a save that changed a module setting tells the navigation', () => {
  assert.equal(touchesModules(['orchestration.enabled']), true);
  assert.equal(touchesModules(['orchestration.project.enabled', 'ui.timezone']), true);
  assert.equal(touchesModules(['ui.timezone', 'policy.sync']), false);
  assert.equal(touchesModules([]), false);
  // P13-R05: switching learned memory or the provider layer shows or hides the learned pages.
  assert.equal(touchesModules(['memoryProviders.enabled']), true);
  assert.equal(touchesModules(['memoryProviders.providers.learned']), true);
  assert.equal(touchesModules(['memoryProviders.project.learned']), true);
  assert.equal(touchesModules(['learnedMemory.training.enabled']), true);
  assert.equal(touchesModules(['learnedMemory.training.project.enabled']), true);
  assert.equal(touchesModules(['ui.memoryProviders.enabled']), false);
});

// Learned memory and training (P13 decision 1, OD-35 answers 1 and 2).

const LEARNED_ANSWER = {
  text: '6 settings',
  settings: {
    'memoryProviders.enabled': true,
    'memoryProviders.providers.learned': false,
    'learnedMemory.training.enabled': false,
    'memoryProviders.project.learned': true,
    'learnedMemory.training.trainer.command': 'trainer\n--run',
    'learnedMemory.training.allowExternalTraining': false,
    'learnedMemory.training.maxMemoryMb': 4096,
  },
  schema: [
    { key: 'memoryProviders.enabled', group: 'learned', label: 'Memory provider layer', description: 'The memory provider layer on this machine.', type: 'boolean', default: false, scope: 'machine' },
    { key: 'memoryProviders.providers.learned', group: 'learned', label: 'Learned memory', description: 'Derived knowledge records.', type: 'boolean', default: false, scope: 'machine' },
    { key: 'learnedMemory.training.enabled', group: 'learned', label: 'Training', description: 'Training jobs may run.', type: 'boolean', default: false, scope: 'machine' },
    { key: 'memoryProviders.project.learned', group: 'learned', label: 'Allow learned memory in this project', description: 'Switch it off for this project only.', type: 'boolean', default: true, scope: 'project' },
    { key: 'learnedMemory.training.trainer.command', group: 'learned', label: 'Trainer command', description: 'Set only in ~/.ax/config.json.', type: 'text', default: '', readOnly: true, scope: 'machine' },
    { key: 'learnedMemory.training.allowExternalTraining', group: 'learned', label: 'External training', description: 'Not permitted.', type: 'boolean', default: false, readOnly: true, scope: 'machine' },
    { key: 'learnedMemory.training.maxMemoryMb', group: 'learned', label: 'Memory per training job', description: 'Most memory.', type: 'integer', default: 8192, readOnly: true, unit: 'MB', scope: 'machine' },
  ],
  status: {
    modules: {
      orchestration: { enabled: false, reason: 'off', maxConcurrency: 1, notes: [] },
      learnedMemory: {
        enabled: false,
        reason: 'learned memory is off on this machine: switch on memoryProviders.providers.learned',
        training: { enabled: false, reason: 'learned memory is off, so training is off too' },
        providers: { enabled: true, kinds: ['lexical', 'vector'], order: ['vector', 'lexical'], timeoutMs: 250 },
        warnings: ['ax.json: memoryProviders.timeoutMs is not a number; the default is used'],
      },
    },
  },
};

const learned = () => {
  const parsed = parseSettings(LEARNED_ANSWER);
  assert.ok(parsed);
  return parsed;
};
const learnedDef = (key: string): SettingDef => {
  const found = learned().schema.find((d) => d.key === key);
  assert.ok(found, key);
  return found;
};

test('learned banner reads status.modules.learnedMemory', () => {
  const parsed = learned();
  assert.deepEqual(parsed.modules.learnedMemory, {
    enabled: false,
    reason: 'learned memory is off on this machine: switch on memoryProviders.providers.learned',
    training: { enabled: false, reason: 'learned memory is off, so training is off too' },
    providers: { enabled: true, kinds: ['lexical', 'vector'], order: ['vector', 'lexical'], timeoutMs: 250 },
    warnings: ['ax.json: memoryProviders.timeoutMs is not a number; the default is used'],
  });
  assert.deepEqual(sectionsOf(parsed.schema).map((s) => s.section.label), ['Learned memory']);
  const off = learnedBanner(parsed.modules.learnedMemory);
  assert.ok(off);
  assert.equal(off.tone, 'info');
  assert.equal(off.title, 'Learned memory is off');
  assert.deepEqual(off.lines, [
    'Off: learned memory is off on this machine: switch on memoryProviders.providers.learned. Its pages, except the overview, are hidden. Stored records are kept.',
    'Training is off: learned memory is off, so training is off too.',
    'The memory provider layer is on, so recall is routed through the providers (vector, lexical), not only learned memory.',
    SWITCH_ON_HINT,
    'Warning: ax.json: memoryProviders.timeoutMs is not a number; the default is used',
  ]);
  // OD-36: the banner says the switches are turned on on the server only.
  assert.match(SWITCH_ON_HINT, /`ax settings set memoryProviders\.enabled=true memoryProviders\.providers\.learned=true`/);
  assert.match(SWITCH_ON_HINT, /on the server only/);
  const on = learnedBanner(parseLearnedMemory({
    enabled: true, reason: null,
    training: { enabled: true, reason: null },
    providers: { enabled: true, kinds: ['learned'], order: [], timeoutMs: 250 },
    warnings: [],
  }));
  assert.equal(on?.tone, 'ok');
  assert.equal(on?.title, 'Learned memory is on');
  assert.match(on?.lines[0] ?? '', /advisory/);
  assert.match(on?.lines[1] ?? '', /^Training is on/);
  assert.match(on?.lines[2] ?? '', /\(learned\)/);
  // Training never shows on while learned memory is off, whatever the answer says.
  const odd = parseLearnedMemory({ enabled: false, reason: 'off', training: { enabled: true, reason: null } });
  assert.equal(odd?.training.enabled, false);
  assert.equal(odd?.providers.enabled, false);
  assert.match(learnedBanner(odd)?.lines[2] ?? '', /layer is off/);
  // An older server sends none: no banner.
  assert.equal(parseSettings(ANSWER)?.modules.learnedMemory, null);
  assert.equal(learnedBanner(null), null);
  for (const raw of [null, 'on', {}, { enabled: 'yes' }]) assert.equal(parseLearnedMemory(raw), null);
});

test('read-only machine rows are not editable', () => {
  const parsed = learned();
  const command = learnedDef('learnedMemory.training.trainer.command');
  const external = learnedDef('learnedMemory.training.allowExternalTraining');
  const memory = learnedDef('learnedMemory.training.maxMemoryMb');
  for (const def of [command, external, memory]) {
    assert.equal(def.readOnly, true, def.key);
    assert.equal(def.scope, 'machine', def.key);
    assert.equal(isEditable(def), false, def.key);
    assert.ok(readOnlyReason(def), def.key);
  }
  assert.match(readOnlyReason(command) ?? '', /~\/\.ax\/config\.json on the server machine/);
  assert.match(readOnlyReason(command) ?? '', /would run programs/);
  assert.match(readOnlyReason(memory) ?? '', /A project may lower a limit in its ax\.json/);
  assert.match(readOnlyReason(external) ?? '', /Not permitted in this release/);
  // Rows the server does not lock are editable and carry no lock reason.
  for (const key of ['memoryProviders.providers.learned', 'learnedMemory.training.enabled', 'memoryProviders.project.learned']) {
    assert.equal(isEditable(learnedDef(key)), true, key);
    assert.equal(readOnlyReason(learnedDef(key)), null, key);
  }
  // A draft that touches them is never changed, sent or checked.
  const draft = {
    ...parsed.settings,
    'learnedMemory.training.trainer.command': 'other-trainer',
    'learnedMemory.training.allowExternalTraining': true,
    'learnedMemory.training.maxMemoryMb': 1,
    'memoryProviders.providers.learned': true,
  };
  assert.deepEqual(changedKeys(parsed.schema, parsed.settings, draft), ['memoryProviders.providers.learned']);
  assert.deepEqual(payload(parsed.schema, parsed.settings, draft), { 'memoryProviders.providers.learned': true });
  assert.deepEqual(problems(parsed.schema, parsed.settings, draft), {});
  // Shown as values, not as editable text.
  assert.equal(readOnlyText(external, false), 'Off');
  assert.equal(readOnlyText(memory, 4096), '4096 MB');
  assert.equal(readOnlyText(command, 'trainer\n--run'), 'trainer\n--run');
  assert.equal(readOnlyText(command, null), '');
  // Another read-only row keeps a generic reason.
  assert.match(readOnlyReason({ ...command, group: 'command-center', key: 'ship.git_roots' }) ?? '', /does not let it be changed/);
});

test('layer row explains recall routing', () => {
  const layer = learnedDef(PROVIDER_LAYER);
  assert.equal(isEditable(layer), true);
  const notes = rowNotes(layer);
  assert.equal(notes.length, 1);
  assert.match(notes[0] ?? '', /recall routing/);
  assert.match(notes[0] ?? '', /every project on this machine/);
  // The note does not depend on the server's description (an older text says less).
  assert.deepEqual(rowNotes({ ...layer, description: '' }), notes);
  assert.deepEqual(rowNotes(learnedDef('memoryProviders.providers.learned')), []);
  assert.equal(rowNotes(learnedDef('learnedMemory.training.trainer.command')).length, 1);
});

// OD-36 (P13-C02): a remote answer locks the machine-wide switches with the server's reason.
const MACHINE_WIDE = 'machine-wide; change it with `ax settings set` on the server';
const SWITCHES = ['memoryProviders.enabled', 'memoryProviders.providers.learned', 'learnedMemory.training.enabled'];
const REMOTE_LEARNED_ANSWER = {
  ...LEARNED_ANSWER,
  schema: LEARNED_ANSWER.schema.map((d) => (SWITCHES.includes(d.key) ? { ...d, readOnly: true, readOnlyReason: MACHINE_WIDE } : d)),
};

test('machine-wide switches are read-only remotely with the server reason', () => {
  const parsed = parseSettings(REMOTE_LEARNED_ANSWER);
  assert.ok(parsed);
  const def = (key: string): SettingDef => {
    const found = parsed.schema.find((d) => d.key === key);
    assert.ok(found, key);
    return found;
  };
  for (const key of SWITCHES) {
    assert.equal(def(key).readOnly, true, key);
    assert.equal(def(key).readOnlyReason, MACHINE_WIDE, key);
    assert.equal(isEditable(def(key)), false, key);
    assert.equal(readOnlyReason(def(key)), 'Machine-wide; change it with `ax settings set` on the server.', key);
  }
  // The layer row keeps its recall note next to the reason.
  const notes = rowNotes(def(PROVIDER_LAYER));
  assert.equal(notes.length, 2);
  assert.match(notes[0] ?? '', /^Machine-wide; change it with `ax settings set` on the server\.$/);
  assert.match(notes[1] ?? '', /recall routing/);
  // The project restriction stays editable.
  const project = def('memoryProviders.project.learned');
  assert.equal(isEditable(project), true);
  assert.equal(project.readOnlyReason, undefined);
  assert.equal(readOnlyReason(project), null);
  // A draft that flips a switch is never sent; the project row is.
  const draft = {
    ...parsed.settings,
    'memoryProviders.providers.learned': true,
    'learnedMemory.training.enabled': true,
    'memoryProviders.project.learned': false,
  };
  assert.deepEqual(changedKeys(parsed.schema, parsed.settings, draft), ['memoryProviders.project.learned']);
  assert.deepEqual(payload(parsed.schema, parsed.settings, draft), { 'memoryProviders.project.learned': false });
  // A reason on a row that is not read-only, or an empty one, is not kept.
  const loose = parseSettings({
    ...LEARNED_ANSWER,
    schema: LEARNED_ANSWER.schema.map((d) => (d.key === 'memoryProviders.project.learned' ? { ...d, readOnlyReason: MACHINE_WIDE } : d.key === PROVIDER_LAYER ? { ...d, readOnly: true, readOnlyReason: '  ' } : d)),
  });
  assert.equal(loose?.schema.find((d) => d.key === 'memoryProviders.project.learned')?.readOnlyReason, undefined);
  assert.equal(loose?.schema.find((d) => d.key === PROVIDER_LAYER)?.readOnlyReason, undefined);
});

test('the source of a personal setting is read, other values are left out', () => {
  const parsed = parseSettings({ ...ANSWER, sources: { 'context.budgetTokens': '.ax/settings.json', bad: 7, empty: '' } });
  assert.deepEqual(parsed?.sources, { 'context.budgetTokens': '.ax/settings.json' });
  assert.deepEqual(parseSettings(ANSWER)?.sources, {});
});
