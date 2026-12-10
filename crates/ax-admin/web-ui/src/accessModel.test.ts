import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  ago, allowedScopes, isLastOwner, isOwnClient, isSelf, issuedToken, mayToggleRole, mayTouch, memberProblem,
  parseClients, parseInfo, parseMembers, parseNodes, parseTime, sameSet, toggleRole,
  type AccessInfo, type Member,
} from './accessModel.ts';

const DESCRIBE = {
  can: { team: true, clients: true, nodes: false },
  caller: { label: 'client:c1', memberId: 'm-admin', clientId: 'c1', role: 'admin' },
  roles: [
    { id: 'owner', label: 'Owner', description: 'Full control.', scopes: ['memory:read', 'memory:write', 'admin:team'] },
    { id: 'admin', label: 'Admin', description: 'Manage people.', scopes: ['memory:read', 'memory:write', 'admin:team'] },
    { id: 'member', label: 'Member', description: 'Read and write.', scopes: ['memory:read', 'memory:write'] },
    { id: 'readonly', label: 'Read-only', description: 'Read.', scopes: ['memory:read'] },
  ],
  scopes: ['memory:read', 'memory:write', 'admin:team'],
  clientTypes: [{ id: 'cli', label: 'CLI' }, { id: 'cursor', label: 'Cursor' }],
};
const info = (role: string | null = 'admin'): AccessInfo => {
  const parsed = parseInfo({ ...DESCRIBE, caller: { ...DESCRIBE.caller, role } });
  assert.ok(parsed);
  return parsed;
};
const member = (over: Partial<Member> = {}): Member => ({ id: 'm1', name: 'Mo', email: null, role: 'member', roles: ['member'], active: true, createdAt: null, globalPolicyManager: false, ...over });

test('the describe answer is read, and anything else is refused', () => {
  const parsed = info();
  assert.deepEqual(parsed.can, { team: true, clients: true, nodes: false });
  assert.deepEqual(parsed.caller, { label: 'client:c1', memberId: 'm-admin', clientId: 'c1', role: 'admin', owner: false });
  assert.equal(parsed.roles.length, 4);
  assert.deepEqual(parsed.roles[3], { id: 'readonly', label: 'Read-only', description: 'Read.', scopes: ['memory:read'] });
  assert.deepEqual(parsed.clientTypes, DESCRIBE.clientTypes);
  for (const raw of [null, 'x', [], {}, { can: {} }, { caller: {} }, { can: [], caller: {} }]) assert.equal(parseInfo(raw), null);
  // An API key has no member; odd values read as "no".
  const key = parseInfo({ can: { team: 'yes', clients: 1, nodes: true }, caller: { label: 'key:ops', memberId: null, clientId: '', role: null }, roles: [{ id: '' }, { id: 'x' }, 7], clientTypes: 'no' });
  assert.deepEqual(key?.can, { team: false, clients: false, nodes: true });
  assert.deepEqual(key?.caller, { label: 'key:ops', memberId: null, clientId: null, role: null, owner: false });
  assert.deepEqual(key?.roles, [{ id: 'x', label: 'x', description: '', scopes: [] }]);
  assert.deepEqual(key?.clientTypes, []);
});

test('members, clients, tokens and nodes are read from the server rows', () => {
  const members = parseMembers({ members: [
    { id: 'a', display_name: 'Ada', email: 'ada@x.test', role: 'admin', roles: ['admin', 'member'], status: 'active', created_at: '2026-01-02 03:04:05' },
    { id: 'b', role: 'member', status: 'disabled' },
    { display_name: 'no id' }, 'junk',
  ] });
  assert.deepEqual(members, [
    { id: 'a', name: 'Ada', email: 'ada@x.test', role: 'admin', roles: ['admin', 'member'], active: true, createdAt: '2026-01-02 03:04:05', globalPolicyManager: false },
    { id: 'b', name: 'b', email: null, role: 'member', roles: ['member'], active: false, createdAt: null, globalPolicyManager: false },
  ]);
  assert.deepEqual(parseMembers(null), []);
  assert.deepEqual(parseMembers({ members: 'x' }), []);

  const { clients, tokens } = parseClients({
    clients: [{ id: 'c', member_id: 'a', display_name: 'Laptop', client_type: 'cli', scopes: ['memory:read', 3], status: 'active', last_seen_at: null }, { id: 'd', status: 'revoked' }],
    credentials: [{ id: 't', client_id: 'c', token_prefix: 'axc_12345678', created_at: '2026-01-02 03:04:05', last_used_at: null, revoked_at: null }, { id: 'u', client_id: 'c', revoked_at: '2026-01-03 00:00:00' }],
  });
  assert.deepEqual(clients[0], { id: 'c', memberId: 'a', name: 'Laptop', type: 'cli', scopes: ['memory:read'], revoked: false, lastSeenAt: null });
  assert.equal(clients[1]?.revoked, true);
  assert.deepEqual(tokens[0], { id: 't', clientId: 'c', prefix: 'axc_12345678', createdAt: '2026-01-02 03:04:05', lastUsedAt: null, revoked: false });
  assert.equal(tokens[1]?.revoked, true);
  assert.deepEqual(parseClients(7), { clients: [], tokens: [] });

  assert.deepEqual(parseNodes({ nodes: [{ id: 'n', display_name: 'Replica', role: 'replica', endpoint: 'https://r.test', trust_state: 'trusted', last_seen_at: 'x', last_sync_at: null }] }),
    [{ id: 'n', name: 'Replica', role: 'replica', endpoint: 'https://r.test', trust: 'trusted', lastSeenAt: 'x', lastSyncAt: null }]);
  assert.deepEqual(parseNodes(undefined), []);
});

test('a token is taken from the issuing answer only', () => {
  assert.deepEqual(issuedToken({ credential: { id: 't', token: 'axc_secret', token_prefix: 'axc_secr' } }), { id: 't', token: 'axc_secret', prefix: 'axc_secr' });
  for (const raw of [null, {}, { credential: null }, { credential: { id: 't' } }, { credential: { token: '' } }, { clients: [] }]) assert.equal(issuedToken(raw), null);
});

test('client scopes are limited by the strongest role of the member', () => {
  assert.deepEqual(allowedScopes(info(), member({ role: 'readonly' })), ['memory:read']);
  assert.deepEqual(allowedScopes(info(), member({ role: 'admin' })), ['memory:read', 'memory:write', 'admin:team']);
  assert.deepEqual(allowedScopes(info(), member({ role: 'unknown' })), []);
  assert.deepEqual(allowedScopes(info(), undefined), []);
});

test('an appointed global policy manager may carry that one scope more', () => {
  const server = { ...info(), scopes: [...info().scopes, 'admin:global-policy'] };
  const manager = member({ globalPolicyManager: true });
  assert.deepEqual(allowedScopes(server, manager), ['memory:read', 'memory:write', 'admin:global-policy']);
  // Not without the appointment, not for a read-only member, and not on a server that does not know the scope.
  assert.deepEqual(allowedScopes(server, member()), ['memory:read', 'memory:write']);
  assert.deepEqual(allowedScopes(server, member({ role: 'readonly', globalPolicyManager: true })), ['memory:read']);
  assert.deepEqual(allowedScopes(info(), manager), ['memory:read', 'memory:write']);
  // The list says who is appointed; anything but `true` is no appointment.
  const read = parseMembers({ members: [{ id: 'a', role: 'member', global_policy_manager: true }, { id: 'b', role: 'member', global_policy_manager: 'yes' }, { id: 'c', role: 'member' }] });
  assert.deepEqual(read.map((m) => m.globalPolicyManager), [true, false, false]);
});

test('ownership is touched by owners only', () => {
  const owner = member({ id: 'o', role: 'owner', roles: ['owner', 'member'] });
  assert.equal(mayTouch(info('admin'), owner), false);
  assert.equal(mayTouch(info(null), owner), false);
  assert.equal(mayTouch(info('owner'), owner), true);
  // The admin grant: no member, but the server says it has an owner's rights.
  const grant = parseInfo({ ...DESCRIBE, caller: { label: 'api-key:ops', memberId: null, clientId: null, role: null, owner: true } }) as AccessInfo;
  assert.equal(mayTouch(grant, owner), true);
  assert.equal(mayToggleRole(grant, member(), 'owner'), true);
  for (const odd of ['true', 1, null]) assert.equal(parseInfo({ ...DESCRIBE, caller: { ...DESCRIBE.caller, owner: odd } })?.caller.owner, false);
  assert.equal(mayTouch(info('admin'), member()), true);
  assert.equal(mayTouch(info('admin'), undefined), true);
  assert.equal(mayToggleRole(info('admin'), member(), 'owner'), false);
  assert.equal(mayToggleRole(info('admin'), member(), 'admin'), true);
  assert.equal(mayToggleRole(info('owner'), member(), 'owner'), true);
  assert.equal(mayToggleRole(info('admin'), owner, 'member'), false);
  assert.equal(mayToggleRole(info('owner'), owner, 'member'), true);
});

test('the caller and the last owner are recognised', () => {
  assert.equal(isSelf(info(), member({ id: 'm-admin' })), true);
  assert.equal(isSelf(info(), member()), false);
  assert.equal(isSelf(parseInfo({ can: {}, caller: { label: 'key:x' } }) as AccessInfo, member()), false);
  assert.equal(isOwnClient(info(), 'c1'), true);
  assert.equal(isOwnClient(info(), 'c2'), false);
  const a = member({ id: 'a', roles: ['owner'], role: 'owner' });
  const b = member({ id: 'b', roles: ['owner'], role: 'owner' });
  assert.equal(isLastOwner([a, member()], a), true);
  assert.equal(isLastOwner([a, b], a), false);
  assert.equal(isLastOwner([a, { ...b, active: false }], a), true);
  assert.equal(isLastOwner([a], { ...a, active: false }), false);
  assert.equal(isLastOwner([a, member()], member()), false);
});

test('roles toggle in catalog order and the last one stays', () => {
  assert.deepEqual(toggleRole(info(), ['member'], 'admin'), ['admin', 'member']);
  assert.deepEqual(toggleRole(info(), ['admin', 'member'], 'admin'), ['member']);
  assert.deepEqual(toggleRole(info(), ['member'], 'member'), ['member']);
  assert.deepEqual(toggleRole(info(), ['readonly', 'owner'], 'member'), ['owner', 'member', 'readonly']);
  assert.equal(sameSet(['a', 'b'], ['b', 'a']), true);
  assert.equal(sameSet(['a'], ['a', 'b']), false);
  assert.equal(sameSet(['a', 'c'], ['a', 'b']), false);
  assert.equal(sameSet([], []), true);
});

test('times are read as UTC and shown as an age', () => {
  assert.equal(parseTime('2026-01-02 03:04:05'), Date.UTC(2026, 0, 2, 3, 4, 5));
  assert.equal(parseTime('2026-01-02T03:04:05Z'), Date.UTC(2026, 0, 2, 3, 4, 5));
  assert.equal(parseTime('2026-01-02T04:04:05+01:00'), Date.UTC(2026, 0, 2, 3, 4, 5));
  assert.equal(parseTime('nonsense'), null);
  assert.equal(parseTime(null), null);
  const now = Date.UTC(2026, 0, 2, 12, 0, 0);
  assert.equal(ago('2026-01-02 11:59:30', now), 'just now');
  assert.equal(ago('2026-01-02 11:59:00', now), '1 min ago');
  assert.equal(ago('2026-01-02 11:01:00', now), '59 min ago');
  assert.equal(ago('2026-01-02 11:00:00', now), '1 h ago');
  assert.equal(ago('2026-01-01 12:01:00', now), '23 h ago');
  assert.equal(ago('2026-01-01 12:00:00', now), '1 d ago');
  assert.equal(ago('2026-01-02 12:05:00', now), 'just now');
  assert.equal(ago(null, now), 'never');
  assert.equal(ago('nonsense', now, 'not seen'), 'not seen');
});

test('the add member form says what is missing', () => {
  assert.equal(memberProblem('Ada', '', ['member']), null);
  assert.equal(memberProblem('Ada', ' ada@x.test ', ['member']), null);
  assert.equal(memberProblem('  ', '', ['member']), 'Enter a name.');
  assert.equal(memberProblem('x'.repeat(100), '', ['member']), null);
  assert.equal(memberProblem('x'.repeat(101), '', ['member']), 'Use at most 100 characters for the name.');
  assert.equal(memberProblem('Ada', 'nope', ['member']), 'Enter an email address, or leave it empty.');
  assert.equal(memberProblem('Ada', 'a b@x.test', ['member']), 'Enter an email address, or leave it empty.');
  assert.equal(memberProblem('Ada', '', []), 'Choose at least one role.');
});
