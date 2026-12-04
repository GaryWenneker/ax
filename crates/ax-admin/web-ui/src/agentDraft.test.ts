import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  SECTIONS, LIST_MODE_FIELDS, fallbacksText, fallbacksValue, getPath, jsonErrorOffset, listText, listValue, numberField, networkForm, networkValue, newAgentDraft, sectionKeys, setPath, fromSource, toSource, unknownKeys, draftSaveArgs, draftFrom, renameProblem, draftChanged, withMachineCap, holdNumber, heldStill, numberText,
  type Frontmatter,
} from './agentDraft.ts';

// SPEC-08 U6 (Q8-3): a new agent starts restrictive.
test('a new agent starts with the restrictive defaults', () => {
  const draft = newAgentDraft('reviewer', 2.5);
  const fm = draft.frontmatter;
  assert.equal(fm.name, 'reviewer');
  assert.equal(fm.enabled, true, 'U6 does not switch a new agent off');
  assert.equal(fm.maxTurns, 20);
  assert.deepEqual(fm.executionPolicy, { requiresApproval: true, timeoutSecs: 1800 });
  assert.deepEqual(fm.budget, { maxCostUsd: 2.5 });
  assert.deepEqual(fm.permissions, { filesystem: 'read', network: 'none', gitCommit: false, gitPush: false, deploy: false });
  assert.equal('tools' in fm, false, 'no allowlist: all tools of the runtime');
  assert.deepEqual(fm.context, { matching: false });
  // Without a machine default there is no cost cap to copy.
  assert.equal('budget' in newAgentDraft('reviewer').frontmatter, false);
});

test('every known key belongs to one section and the rest are unknown', () => {
  const seen = new Set<string>();
  for (const section of SECTIONS) {
    for (const key of section.keys) {
      assert.equal(seen.has(key), false, `${key} is in two sections`);
      seen.add(key);
    }
  }
  assert.ok(sectionKeys('permissions').includes('grants'));
  assert.deepEqual(unknownKeys({ name: 'a', description: 'b', colour: 'red', status: 'approved', 'x-team': 1 }), ['colour', 'x-team']);
});

test('setting a path keeps the other keys and their order; clearing removes it', () => {
  const fm: Frontmatter = { name: 'a', colour: 'red', description: 'd', permissions: { network: 'none' }, zeta: [1] };
  const one = setPath(fm, 'permissions.filesystem', 'write');
  assert.deepEqual(Object.keys(one), ['name', 'colour', 'description', 'permissions', 'zeta']);
  assert.deepEqual(one.permissions, { network: 'none', filesystem: 'write' });
  assert.deepEqual(fm.permissions, { network: 'none' }, 'the input is not changed');
  const added = setPath(one, 'model', 'sonnet');
  assert.deepEqual(Object.keys(added).at(-1), 'model');
  const cleared = setPath(setPath(added, 'permissions.network', undefined), 'permissions.filesystem', undefined);
  assert.equal('permissions' in cleared, false, 'an emptied section goes');
  assert.equal(getPath(added, 'permissions.filesystem'), 'write');
  assert.equal(getPath(added, 'budget.maxCostUsd'), undefined);
  assert.equal('model' in setPath(added, 'model', ''), false, 'empty text clears');
  assert.deepEqual(setPath(added, 'skills', []).skills, undefined, 'an empty list clears');
});

/** A small seeded generator, so a failure names a case that can be run again. */
function random(seed: number) {
  let state = seed;
  return () => {
    state = (state * 1103515245 + 12345) % 2147483648;
    return state / 2147483648;
  };
}

function anyValue(next: () => number, depth: number): unknown {
  const pick = Math.floor(next() * (depth > 1 ? 5 : 7));
  switch (pick) {
    case 0: return `text ${Math.floor(next() * 1000)}: with "quotes", # and a\nsecond line`;
    case 1: return Math.floor(next() * 10_000) / 100;
    case 2: return next() > 0.5;
    case 3: return null;
    case 4: return ['yes', 'no', 'on', '1.0', '', '~', 'null', '0x1F'][Math.floor(next() * 8)];
    case 5: return Array.from({ length: Math.floor(next() * 3) }, () => anyValue(next, depth + 1));
    default: return Object.fromEntries(Array.from({ length: 1 + Math.floor(next() * 3) }, (_, i) => [`k${i}-${Math.floor(next() * 99)}`, anyValue(next, depth + 1)]));
  }
}

/** Frontmatter with known keys and unknown ones, in a random order. */
function anyFrontmatter(seed: number): Frontmatter {
  const next = random(seed);
  const entries: [string, unknown][] = [
    ['name', `agent-${seed}`],
    ['description', 'Reviews: the diff'],
    ['permissions', { network: 'none', filesystem: 'read' }],
    ['skills', ['a', 'b']],
    ['maxTurns', 20],
  ];
  for (let i = 0; i < 1 + Math.floor(next() * 4); i++) entries.push([`x-${seed}-${i}`, anyValue(next, 0)]);
  entries.push(['zz unknown', { nested: anyValue(next, 1) }]);
  for (let i = entries.length - 1; i > 0; i--) {
    const j = Math.floor(next() * (i + 1));
    const swap = entries[i]!;
    entries[i] = entries[j]!;
    entries[j] = swap;
  }
  return Object.fromEntries(entries);
}

// SPEC-08 U8 scenario 7: form → source → form returns the same object, keys in order.
test('source and back returns the same frontmatter, unknown keys and their order kept', () => {
  for (let seed = 1; seed <= 300; seed++) {
    const fm = anyFrontmatter(seed);
    for (const format of ['yaml', 'json'] as const) {
      const back = fromSource(toSource(fm, format), format);
      assert.ok(back.ok, `seed ${seed} ${format}: ${back.ok ? '' : back.error}`);
      assert.deepEqual(back.frontmatter, fm, `seed ${seed} ${format}`);
      assert.deepEqual(Object.keys(back.frontmatter), Object.keys(fm), `seed ${seed} ${format}: key order`);
    }
    // A form edit between the two keeps the unknown keys too.
    const edited = setPath(fm, 'permissions.network', 'any');
    const again = fromSource(toSource(edited, 'yaml'), 'yaml');
    assert.ok(again.ok);
    assert.deepEqual(unknownKeys(again.frontmatter), unknownKeys(fm), `seed ${seed}`);
  }
});

// U8 exception (review 08-1): a key that is a whole number, such as `2024`, is ordered first by
// every JavaScript object, also the agent read from the server. Its value is kept; its place is not.
test('a key that is a whole number keeps its value, and is ordered first', () => {
  const fm = { name: 'a', description: 'b', '2024': { owner: 'x' }, 'x-note': 'kept' };
  for (const format of ['yaml', 'json'] as const) {
    const back = fromSource(toSource(fm, format), format);
    assert.ok(back.ok);
    assert.deepEqual(back.frontmatter, fm);
    assert.equal(Object.keys(back.frontmatter)[0], '2024');
    assert.deepEqual(unknownKeys(back.frontmatter), unknownKeys(fm));
  }
});

test('a parse error names the line and keeps nothing half-read', () => {
  // A key written twice is named on its line.
  const broken = fromSource('name: a\ndescription: b\nname: c\n', 'yaml');
  assert.equal(broken.ok, false);
  assert.ok(!broken.ok && broken.line === 3, JSON.stringify(broken));
  const json = fromSource('{\n  "name": "a",\n  "description": \n}', 'json');
  assert.equal(json.ok, false);
  assert.ok(!json.ok && json.line === 4, JSON.stringify(json));
  const list = fromSource('- a\n- b\n', 'yaml');
  assert.ok(!list.ok && /object|map/.test(list.error), JSON.stringify(list));
  const empty = fromSource('', 'yaml');
  assert.ok(!empty.ok, 'empty source is not an agent');
});

// SPEC-08 U1, U10: one write path, ax_policy_manage, with create or basedOn.
test('a save sends the frontmatter and body with create or basedOn', () => {
  const draft = draftFrom({ item: { frontmatter: { name: 'a', description: 'b', colour: 'red', status: 'approved', scope: 'project' }, body: 'Do it.' } , version: 4 });
  assert.ok(draft);
  assert.equal(draft.version, 4);
  assert.deepEqual(draftSaveArgs(draft), {
    kind: 'agent', action: 'save', basedOn: 4,
    item: { frontmatter: { name: 'a', description: 'b', colour: 'red', status: 'approved', scope: 'project' }, body: 'Do it.' },
  });
  const fresh = newAgentDraft('new-one');
  assert.equal(draftSaveArgs(fresh).create, true);
  assert.equal('basedOn' in draftSaveArgs(fresh), false);
  assert.equal(draftFrom({ item: { frontmatter: [], body: 1 } }), null, 'a malformed read is not a draft');
});

// The scanner that names the line agrees with the engine on what is valid JSON.
test('the JSON scanner accepts exactly what JSON.parse accepts', () => {
  const valid = (text: string) => { try { JSON.parse(text); return true; } catch { return false; } };
  for (let seed = 1; seed <= 200; seed++) {
    const text = toSource(anyFrontmatter(seed), 'json');
    assert.equal(jsonErrorOffset(text), null, `seed ${seed}`);
    const next = random(seed);
    for (let i = 0; i < 5; i++) {
      // Drop, double or replace one character.
      const at = Math.floor(next() * text.length);
      const changes = [text.slice(0, at) + text.slice(at + 1), text.slice(0, at) + text[at] + text.slice(at), text.slice(0, at) + ',:}]"{['[i % 7] + text.slice(at + 1)];
      for (const changed of changes) {
        assert.equal(jsonErrorOffset(changed) === null, valid(changed), `seed ${seed}: ${JSON.stringify(changed)}`);
      }
    }
  }
  for (const literal of ['1', '-0.5e3', '"a\\u00e9"', '[]', '{}', ' [1, {"a": null}] ']) assert.equal(jsonErrorOffset(literal), null, literal);
  for (const broken of ['', '01', '[1,]', '{"a":1,}', '"\\x"', 'nul', '{"a" 1}']) assert.notEqual(jsonErrorOffset(broken), null, broken);
});

test('list, number and network fields read and write the stored shapes', () => {
  assert.equal(listText(['Read', 'Grep']), 'Read, Grep');
  assert.equal(listText('Read, Grep'), 'Read, Grep', 'policy also writes tools as text');
  assert.equal(listText(undefined), '');
  assert.deepEqual(listValue(' Read,, Grep ,'), ['Read', 'Grep']);
  assert.equal(listValue('  '), undefined, 'empty clears');
  assert.deepEqual(numberField('20', { integer: true, min: 1 }), { value: 20, error: null });
  assert.deepEqual(numberField('', { integer: true, min: 1 }), { value: undefined, error: null });
  assert.equal(numberField('2.5', { integer: true, min: 1 }).error, 'A whole number');
  assert.equal(numberField('0', { integer: true, min: 1 }).error, 'At least 1');
  assert.equal(numberField('abc', {}).error, 'A number');
  assert.deepEqual(numberField('0.25', { min: 0 }), { value: 0.25, error: null });
  assert.deepEqual(networkForm('none'), { mode: 'none', hosts: '' });
  assert.deepEqual(networkForm({ allowlist: ['a.dev', 'b.dev'] }), { mode: 'allowlist', hosts: 'a.dev, b.dev' });
  assert.deepEqual(networkForm(undefined), { mode: 'inherit', hosts: '' });
  assert.equal(networkValue({ mode: 'any', hosts: '' }), 'any');
  assert.deepEqual(networkValue({ mode: 'allowlist', hosts: 'a.dev ,b.dev' }), { allowlist: ['a.dev', 'b.dev'] });
  assert.equal(networkValue({ mode: 'inherit', hosts: '' }), undefined);
});

// SPEC-08 U2: the sections, in the order the spec names them.
test('the sections are the ones SPEC-08 U2 names, and each edits its own keys', () => {
  assert.deepEqual(SECTIONS.map((section) => section.title), [
    'General', 'Instructions', 'Context', 'Skills and rules', 'Specifications and plans', 'Vendor and model',
    'Permissions', 'Execution', 'Scheduling', 'Budget', 'Version history', 'Advanced',
  ]);
  assert.deepEqual(sectionKeys('general'), ['name', 'displayName', 'description', 'kind', 'parent', 'tags', 'owner', 'enabled']);
  assert.deepEqual(sectionKeys('skills'), ['skills', 'rules']);
  assert.deepEqual(sectionKeys('specs'), ['specs', 'plans']);
  assert.ok(sectionKeys('permissions').includes('tools') && sectionKeys('permissions').includes('disallowedTools'));
  assert.ok(sectionKeys('budget').includes('maxTurns'));
  assert.deepEqual(sectionKeys('advanced'), ['listMode']);
  // The orchestration sections are stored fields while the module is off (U1).
  assert.deepEqual(SECTIONS.filter((section) => section.orchestration).map((section) => section.id), ['vendor', 'permissions', 'execution', 'scheduling', 'budget']);
});

test('fallbacks read and write as vendor or vendor:model', () => {
  assert.equal(fallbacksText([{ vendor: 'codex', model: 'gpt-5' }, { vendor: 'gemini' }]), 'codex:gpt-5, gemini');
  assert.deepEqual(fallbacksValue(' codex:gpt-5 , gemini ,'), [{ vendor: 'codex', model: 'gpt-5' }, { vendor: 'gemini' }]);
  assert.equal(fallbacksValue(''), undefined, 'empty clears');
  assert.equal(fallbacksText(undefined), '');
  // listMode names only the list fields the server accepts.
  assert.deepEqual([...LIST_MODE_FIELDS], ['fallbacks', 'skills', 'rules', 'specs', 'plans']);
});

// Review 08-2 finding 1: source mode can change `name:`; a save of a stored agent under
// another name would overwrite that agent or loop on a conflict. It is blocked, with a way out.
test('review 08-2: a stored agent cannot be renamed here; a new agent can take any name', () => {
  assert.equal(renameProblem('e2e-writer', { name: 'e2e-writer' }), null);
  assert.equal(renameProblem('e2e-writer', { name: ' e2e-writer ' }), null, 'surrounding spaces are not a rename');
  const renamed = renameProblem('e2e-writer', { name: 'e2e-reviewer' });
  assert.ok(renamed, 'a different name blocks Save');
  assert.match(renamed!, /name of a stored agent cannot change here/);
  assert.match(renamed!, /e2e-writer/, 'it names the name to set back');
  assert.match(renamed!, /Duplicate/, 'it names the way to a new name');
  assert.ok(renameProblem('e2e-writer', {}), 'a removed name is a rename too');
  assert.equal(renameProblem(null, { name: 'anything' }), null, 'a new agent is not renamed');
});

// Review 08-2 finding 2: an alias made toJS throw, which replaced the editor with an error
// boundary and lost the draft. It is a parse error with its line.
test('review 08-2: a YAML alias is a parse error with its line, never a throw', () => {
  const unresolved = fromSource('name: a\ndescription: *bold*\n', 'yaml');
  assert.equal(unresolved.ok, false);
  assert.equal(!unresolved.ok && unresolved.line, 2);
  assert.match(!unresolved.ok ? unresolved.error : '', /\*bold\*/);
  const anchored = fromSource('a: &x 1\nb: *x\n', 'yaml');
  assert.equal(anchored.ok, false);
  assert.equal(!anchored.ok && anchored.line, 2);
  assert.match(!anchored.ok ? anchored.error : '', /alias/i);
  // An anchor without an alias still reads.
  assert.deepEqual(fromSource('a: &x 1\nb: 2\n', 'yaml'), { ok: true, frontmatter: { a: 1, b: 2 } });
});

// Review 08-2 finding 3: closing an editor with changes asks first.
test('review 08-2: a draft is changed when its frontmatter or body differs from the loaded one', () => {
  const loaded = { frontmatter: { name: 'a', description: 'b' }, body: 'text', version: 3 };
  assert.equal(draftChanged(loaded, loaded), false);
  assert.equal(draftChanged({ ...loaded, frontmatter: { ...loaded.frontmatter } }, loaded), false, 'a copy is not a change');
  assert.equal(draftChanged({ ...loaded, version: 4 }, loaded), false, 'a new base version alone is not a change');
  assert.equal(draftChanged({ ...loaded, body: 'other' }, loaded), true);
  assert.equal(draftChanged({ ...loaded, frontmatter: { name: 'a', description: 'c' } }, loaded), true);
  assert.equal(draftChanged({ ...loaded, frontmatter: { name: 'a', description: 'b', owner: 'x' } }, loaded), true);
  assert.equal(draftChanged({ ...loaded, frontmatter: { name: 'a', description: 'b', permissions: { network: { allowlist: ['x'] } } } },
    { ...loaded, frontmatter: { name: 'a', description: 'b', permissions: { network: { allowlist: ['y'] } } } }), true, 'nested values count');
  assert.equal(draftChanged(null, null), false, 'nothing loaded yet: nothing to lose');
});

// Review 08-2 finding 7b: the cap arrives after the editor opened.
test('review 08-2: the machine cap is set on a new agent that has none, and never over one', () => {
  const fresh = newAgentDraft('');
  assert.deepEqual(withMachineCap(fresh, 2.5).frontmatter.budget, { maxCostUsd: 2.5 });
  assert.equal('budget' in fresh.frontmatter, false, 'the input is not changed');
  const capped = newAgentDraft('', 1);
  assert.deepEqual(withMachineCap(capped, 2.5).frontmatter.budget, { maxCostUsd: 1 });
  assert.equal(withMachineCap(fresh, null), fresh);
  assert.equal(withMachineCap(fresh, undefined), fresh);
  assert.equal(withMachineCap(fresh, Number.NaN), fresh);
  const tokens = { ...fresh, frontmatter: { ...fresh.frontmatter, budget: { maxInputTokens: 10 } } };
  assert.deepEqual(withMachineCap(tokens, 2.5).frontmatter.budget, { maxInputTokens: 10, maxCostUsd: 2.5 });
});

// Review 08-3 finding 4: a number field that does not read keeps its text and its
// problem while it is not shown, until the stored value under it is replaced.
test('review 08-3: an invalid number is held by path until the value under it is replaced', () => {
  assert.equal(numberText(5), '5');
  assert.equal(numberText(undefined), '');
  assert.equal(numberText('5'), '', 'only a stored number is shown as one');
  const held = holdNumber({}, 'maxTurns', { text: '0', error: 'At least 1', over: '20' });
  assert.deepEqual(held, { maxTurns: { text: '0', error: 'At least 1', over: '20' } });
  assert.deepEqual(holdNumber(held, 'maxTurns', null), {}, 'a field that reads again holds nothing');
  assert.deepEqual(holdNumber(held, 'budget.maxCostUsd', null), held, 'another path is left as it is');
  const frontmatter: Frontmatter = { name: 'a', maxTurns: 20, budget: { maxCostUsd: 1 } };
  assert.equal(heldStill(held, frontmatter), held, 'the stored value is the one it was typed over: kept, the same object');
  assert.deepEqual(heldStill(held, { ...frontmatter, maxTurns: 30 }), {}, 'the stored value was replaced: the problem goes');
  assert.deepEqual(heldStill(held, { name: 'a' }), {}, 'the stored value was removed: the problem goes');
  const unset = holdNumber({}, 'context.maxTokens', { text: 'x', error: 'A number', over: '' });
  assert.equal(heldStill(unset, { name: 'a' }), unset, 'typed over an unset value: kept while it stays unset');
});
