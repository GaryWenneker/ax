import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  createdKey, grantsOf, keyIdProblem, levelLabel, levelOf, lockReason, mayChoose, mayRemove, parseApiKeys, sorted,
  type ApiKeyRow, type ApiKeysData,
} from './apiKeysModel.ts';

const ANSWER = {
  text: '4 API keys',
  keys: [
    { id: 'ctx', projects: ['alpha'], write: false, admin: false, editable: true, current: false },
    { id: 'wr', projects: ['alpha'], write: true, admin: false, editable: true, current: false },
    { id: 'adm', projects: ['alpha'], write: true, admin: true, editable: true, current: true },
    { id: 'both', projects: ['alpha', 'beta'], write: true, admin: false, editable: false, current: false },
  ],
  project: 'alpha',
  writable: true,
  can: { write: true, admin: true },
};

const data = (change: Partial<ApiKeysData> = {}): ApiKeysData => {
  const parsed = parseApiKeys(ANSWER);
  assert.ok(parsed);
  return { ...parsed, ...change };
};
const key = (id: string, from: ApiKeysData = data()): ApiKeyRow => {
  const found = from.keys.find((k) => k.id === id);
  assert.ok(found, id);
  return found;
};

test('an ax_api_keys answer is read with its keys, project and what the caller may do', () => {
  const parsed = data();
  assert.deepEqual(parsed.keys.map((k) => k.id), ['ctx', 'wr', 'adm', 'both']);
  assert.deepEqual(key('adm'), { id: 'adm', projects: ['alpha'], write: true, admin: true, editable: true, current: true });
  assert.equal(parsed.project, 'alpha');
  assert.equal(parsed.writable, true);
  assert.deepEqual(parsed.can, { write: true, admin: true });
});

test('anything that is not an ax_api_keys answer is refused, and odd rows are read safely', () => {
  for (const raw of [null, undefined, 'text', [], {}, { keys: [] }, { can: {} }, { keys: {}, can: {} }, { keys: [], can: [] }]) {
    assert.equal(parseApiKeys(raw), null);
  }
  const parsed = parseApiKeys({
    keys: [{ id: '' }, 'nonsense', { id: 'a', projects: 'alpha', write: 'yes', admin: true, editable: 1, current: 'true' }, { id: 'b', projects: ['x', 7], write: true, admin: true }],
    can: { write: 'yes' },
  });
  assert.ok(parsed);
  // Truthy is not true: nothing is granted, editable or current by accident.
  assert.deepEqual(parsed.keys, [
    { id: 'a', projects: [], write: false, admin: false, editable: false, current: false },
    { id: 'b', projects: ['x'], write: true, admin: true, editable: false, current: false },
  ]);
  assert.deepEqual(parsed.can, { write: false, admin: false });
  assert.equal(parsed.writable, false);
  assert.equal(parsed.project, '');
});

test('a new key is read from a create answer only', () => {
  assert.deepEqual(createdKey({ ...ANSWER, id: 'ci', key: 'axk_abc' }), { id: 'ci', key: 'axk_abc' });
  for (const raw of [ANSWER, null, 'axk_abc', { key: 'axk_abc' }, { id: 'ci' }, { id: 'ci', key: '' }, { id: 'ci', key: 7 }]) {
    assert.equal(createdKey(raw), null);
  }
});

test('a level and its grants are two views of the same thing', () => {
  assert.equal(levelOf(key('ctx')), 'read');
  assert.equal(levelOf(key('wr')), 'write');
  assert.equal(levelOf(key('adm')), 'admin');
  assert.deepEqual(grantsOf('read'), { write: false, admin: false });
  assert.deepEqual(grantsOf('write'), { write: true, admin: false });
  assert.deepEqual(grantsOf('admin'), { write: true, admin: true });
  for (const level of ['read', 'write', 'admin'] as const) assert.equal(levelOf(grantsOf(level)), level);
  assert.equal(levelLabel('read'), 'Read');
  assert.equal(levelLabel('write'), 'Read & write');
  assert.equal(levelLabel('admin'), 'Admin');
});

test('a key is locked when it covers other projects, outranks the caller, or the server says so', () => {
  assert.equal(lockReason(data(), key('wr')), null);
  assert.match(lockReason(data(), key('both')) ?? '', /also covers other projects/);
  const elsewhere = { ...key('wr'), projects: ['beta'] };
  assert.match(lockReason(data(), elsewhere) ?? '', /also covers other projects/);
  assert.match(lockReason(data(), { ...key('wr'), projects: [] }) ?? '', /also covers other projects/);
  // A client token with admin:clients holds no admin grant.
  const client = data({ can: { write: true, admin: false } });
  assert.equal(lockReason(client, key('adm')), 'This key can do more than your own connection.');
  assert.equal(lockReason(client, key('wr')), null);
  const reader = data({ can: { write: false, admin: false } });
  assert.equal(lockReason(reader, key('wr')), 'This key can do more than your own connection.');
  assert.equal(lockReason(reader, key('ctx')), null);
  // The server has the last word.
  assert.equal(lockReason(data(), { ...key('wr'), editable: false }), 'The server does not let this connection change this key.');
  assert.match(lockReason(data({ writable: false }), key('wr')) ?? '', /not started from a configuration file/);
});

test('nobody chooses a level above their own, and the connected key keeps its admin grant', () => {
  const all = data();
  for (const level of ['read', 'write', 'admin'] as const) {
    assert.equal(mayChoose(all, level), true, level);
    assert.equal(mayChoose(all, level, key('wr')), true, level);
    assert.equal(mayChoose(all, level, key('both')), false, level);
    assert.equal(mayChoose(data({ writable: false }), level), false, level);
  }
  assert.equal(mayChoose(all, 'admin', key('adm')), true);
  assert.equal(mayChoose(all, 'write', key('adm')), false);
  assert.equal(mayChoose(all, 'read', key('adm')), false);
  // Another admin key is not protected.
  assert.equal(mayChoose(all, 'read', { ...key('adm'), current: false }), true);
  const client = data({ can: { write: true, admin: false } });
  assert.equal(mayChoose(client, 'admin'), false);
  assert.equal(mayChoose(client, 'write'), true);
  assert.equal(mayChoose(client, 'admin', key('wr')), false);
  assert.equal(mayChoose(client, 'read', key('wr')), true);
  assert.equal(mayChoose(client, 'read', key('adm')), false);
  const reader = data({ can: { write: false, admin: false } });
  assert.equal(mayChoose(reader, 'write'), false);
  assert.equal(mayChoose(reader, 'read'), true);
});

test('the connected key and a locked key cannot be removed', () => {
  assert.equal(mayRemove(data(), key('wr')), true);
  assert.equal(mayRemove(data(), key('ctx')), true);
  assert.equal(mayRemove(data(), key('adm')), false);
  assert.equal(mayRemove(data(), key('both')), false);
  assert.equal(mayRemove(data({ writable: false }), key('wr')), false);
  assert.equal(mayRemove(data({ can: { write: true, admin: false } }), { ...key('adm'), current: false }), false);
});

test('the name of a new key is checked before the request', () => {
  const { keys } = data();
  for (const good of ['ci', 'CI_runner-2', 'x'.repeat(64), '7']) assert.equal(keyIdProblem(good, keys), null, good);
  assert.equal(keyIdProblem('', keys), 'Enter a name for the key.');
  assert.equal(keyIdProblem('x'.repeat(65), keys), 'Use at most 64 characters.');
  for (const bad of ['my key', 'a/b', 'sleutelé', 'a.b', ' ci']) assert.equal(keyIdProblem(bad, keys), 'Use letters, digits, - and _ only.', bad);
  assert.equal(keyIdProblem('adm', keys), 'A key with this name already exists.');
  assert.equal(keyIdProblem('ADM', keys), null);
});

test('the list shows the connected key first, then by name', () => {
  const { keys } = data();
  assert.deepEqual(sorted(keys).map((k) => k.id), ['adm', 'both', 'ctx', 'wr']);
  assert.deepEqual(keys.map((k) => k.id), ['ctx', 'wr', 'adm', 'both'], 'the input is not reordered');
  assert.deepEqual(sorted([]), []);
});
