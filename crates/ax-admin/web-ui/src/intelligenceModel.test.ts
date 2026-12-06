import { test } from 'node:test';
import assert from 'node:assert/strict';
import { PAGE_SIZE, VIEWS, at, cell, factsOf, filterRows, formArgs, pageCount, pageOf, problemOf, rowsOf, sortRows, stateTone, viewOf } from './intelligenceModel.ts';

const view = (id: string) => {
  const found = viewOf(id);
  assert.ok(found, id);
  return found;
};

test('there is one view per page of the section, each with a read action', () => {
  assert.deepEqual(VIEWS.map((v) => v.id), ['overview', 'providers', 'models', 'credentials', 'capabilities', 'routing', 'policies', 'budgets', 'usage', 'cache', 'jobs', 'schedules', 'evaluations', 'learning', 'proposals', 'audit', 'settings']);
  for (const v of VIEWS) {
    assert.ok(v.action && v.label && v.icon && v.about, v.id);
    assert.ok((v.columns && v.list) || v.facts, `${v.id} shows something`);
    if (v.list) assert.ok(v.rowKey, `${v.id} names its row key`);
  }
  assert.equal(viewOf('nonsense'), undefined);
});

test('no view reads or shows a credential value, and none can set one', () => {
  const everything = JSON.stringify(VIEWS, (_key, value) => (typeof value === 'function' ? value.toString() : value));
  assert.ok(!everything.includes('credential_set'));
  const credentials = view('credentials');
  assert.deepEqual(credentials.columns?.map((c) => c.key), ['provider', 'kind', 'state']);
  assert.equal(credentials.forms, undefined);
  assert.match(credentials.note ?? '', /ax intelligence credential set NAME/);
});

test('a path reads nested values and stops at anything that is not an object', () => {
  assert.equal(at({ a: { b: 2 } }, 'a.b'), 2);
  assert.equal(at({ a: [1] }, 'a.0'), undefined);
  assert.equal(at(null, 'a'), undefined);
  assert.equal(at({ a: null }, 'a.b'), undefined);
});

test('rows and facts come from the answer, and a wrong shape gives none', () => {
  const providers = view('providers');
  assert.deepEqual(rowsOf(providers, { providers: [{ name: 'p' }, 'junk', null, { name: 'q' }] }), [{ name: 'p' }, { name: 'q' }]);
  assert.deepEqual(rowsOf(providers, { providers: 'no' }), []);
  assert.deepEqual(rowsOf(providers, null), []);
  assert.deepEqual(rowsOf(view('cache'), { entries: 1 }), [], 'a view without a table');
  const facts = factsOf(view('overview'), { enabled: false, level: 0, offline: false, externalAllowed: false, localModelsAllowed: false, configError: null, schema: { project: 1 } });
  assert.deepEqual(facts.map((f) => `${f.label}=${f.value}`), ['Enabled=no', 'Level=0', 'Offline=no', 'External requests allowed=no', 'Local models allowed=no', 'Project schema=1']);
  assert.deepEqual(factsOf(view('overview'), { configError: { message: 'level is wrong' } }).map((f) => f.value), ['level is wrong']);
});

test('cells read plainly and never guess a missing value', () => {
  assert.equal(cell(undefined), '—');
  assert.equal(cell(null, 'money'), '—');
  assert.equal(cell('', 'code'), '—');
  assert.equal(cell(true, 'bool'), 'yes');
  assert.equal(cell(false, 'bool'), 'no');
  assert.equal(cell('true', 'bool'), '—');
  assert.equal(cell(10, 'money'), '10.00');
  assert.equal(cell(0.0028, 'money'), '0.0028');
  assert.equal(cell(0, 'money'), '0.00');
  assert.equal(cell(1234567, 'number'), '1,234,567');
  assert.equal(cell(0.6666, 'number'), '0.667');
  assert.equal(cell(0.375, 'percent'), '37.5%');
  assert.equal(cell(1795953600000, 'time'), '2026-11-29 12:00 UTC');
  assert.equal(cell(0, 'time'), '—');
  assert.equal(cell([], 'list'), 'none');
  assert.equal(cell(['a', 'b'], 'list'), 'a, b');
  assert.equal(cell({ cron: '0 3 * * *' }, 'json'), '{"cron":"0 3 * * *"}');
  assert.equal(cell({ a: 1 }), '{"a":1}');
});

test('state words map to a tone, and an unknown word is a warning', () => {
  assert.equal(stateTone('present'), 'ok');
  assert.equal(stateTone('pending'), 'info');
  assert.equal(stateTone('unsafe'), 'danger');
  assert.equal(stateTone('rolled_back'), 'warn');
  assert.equal(stateTone(undefined), 'warn');
});

test('search needs every word, in what the row shows', () => {
  const columns = view('providers').columns ?? [];
  const rows = [{ name: 'primary', type: 'openai', enabled: true }, { name: 'local', type: 'ollama', enabled: false }];
  assert.deepEqual(filterRows(rows, columns, 'OLLAMA').map((r) => r.name), ['local']);
  assert.deepEqual(filterRows(rows, columns, 'openai yes').map((r) => r.name), ['primary'], 'a shown "yes" is searchable');
  assert.deepEqual(filterRows(rows, columns, 'openai no'), []);
  assert.equal(filterRows(rows, columns, '   ').length, 2);
});

test('sorting is by number or by text, with missing values last either way', () => {
  const rows = [{ id: 'b', n: 2 }, { id: 'a', n: 10 }, { id: 'c' }];
  assert.deepEqual(sortRows(rows, { key: 'n', descending: false }).map((r) => r.id), ['b', 'a', 'c']);
  assert.deepEqual(sortRows(rows, { key: 'n', descending: true }).map((r) => r.id), ['a', 'b', 'c']);
  assert.deepEqual(sortRows(rows, { key: 'id', descending: true }).map((r) => r.id), ['c', 'b', 'a']);
  assert.deepEqual(sortRows(rows, null), rows);
  assert.notEqual(sortRows(rows, null), rows, 'a copy');
});

test('paging shows fifty rows and never an empty page past the end', () => {
  const rows = Array.from({ length: 120 }, (_, i) => i);
  assert.equal(PAGE_SIZE, 50);
  assert.equal(pageCount(120), 3);
  assert.equal(pageCount(0), 1);
  assert.deepEqual(pageOf(rows, 0).length, 50);
  assert.deepEqual(pageOf(rows, 2), rows.slice(100));
  assert.deepEqual(pageOf(rows, 9), rows.slice(100));
  assert.deepEqual(pageOf(rows, -1), rows.slice(0, 50));
  assert.deepEqual(pageOf([], 0), []);
});

test('row actions carry the row id, appear only when they apply, and ask before a removal', () => {
  const proposals = view('proposals');
  const pending = { proposalId: 'mem-1', status: 'pending', targetKind: 'memory', targetId: 'm_b' };
  const approved = { ...pending, status: 'approved' };
  const offered = (row: Record<string, unknown>) => (proposals.rowActions ?? []).filter((a) => !a.when || a.when(row)).map((a) => a.action);
  assert.deepEqual(offered(pending), ['proposal_approve', 'proposal_reject', 'proposal_request_revision']);
  assert.deepEqual(offered(approved), ['proposal_rollback']);
  assert.deepEqual(offered({ ...pending, status: 'rejected' }), []);
  assert.deepEqual(proposals.rowActions?.[0]?.args(pending), { id: 'mem-1' });
  assert.match(proposals.rowActions?.[0]?.confirm?.(pending) ?? '', /memory m_b/);
  const remove = view('providers').rowActions?.find((a) => a.action === 'provider_remove');
  assert.match(remove?.confirm?.({ name: 'primary' }) ?? '', /Remove provider primary/);
  const budget = view('budgets').rowActions?.[0];
  assert.deepEqual(budget?.args({ scope: 'capability', scopeId: 'context', period: 'day' }), { scope: 'capability', id: 'context', period: 'day' });
  const cancel = view('jobs').rowActions?.[0];
  assert.equal(cancel?.when?.({ state: 'succeeded' }), false);
  assert.equal(cancel?.when?.({ state: 'running' }), true);
});

test('a form sends numbers as numbers, leaves empty fields out and names a missing one', () => {
  const add = view('budgets').forms?.[0];
  assert.ok(add);
  assert.deepEqual(formArgs(add, { scope: 'user', id: ' ', period: 'month', limit: ' 10 ', hard: true }), { args: { scope: 'user', period: 'month', limit: 10, hard: true } });
  assert.deepEqual(formArgs(add, { scope: 'user', period: 'month', limit: '' }), { missing: 'Limit' });
  assert.deepEqual(formArgs(add, { scope: 'user', period: 'month', limit: 'ten' }), { missing: 'Limit' });
  const offline = view('settings').forms?.find((f) => f.label === 'Go offline');
  assert.ok(offline);
  assert.deepEqual(formArgs(offline, {}), { args: { offline: true } });
  const provider = view('providers').forms?.[0];
  assert.ok(provider);
  assert.deepEqual(formArgs(provider, { name: 'p', type: 'ollama' }), { args: { name: 'p', type: 'ollama', enabled: false } });
});

test('an error body reads as its message and code', () => {
  assert.equal(problemOf('{"error":{"code":"config_invalid","message":"configuration is invalid at `level`"}}'), 'configuration is invalid at `level` (config_invalid)');
  assert.equal(problemOf('{"error":{"message":"only a message"}}'), 'only a message');
  assert.equal(problemOf('plain text'), 'plain text');
  assert.equal(problemOf('{"other":1}'), '{"other":1}');
});
