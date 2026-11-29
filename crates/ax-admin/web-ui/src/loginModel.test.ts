import assert from 'node:assert/strict';
import { test } from 'node:test';
import { loginSummary, memberAsk, parseLogin, passkeyAsk, sessionAsk, seen } from './loginModel.ts';

const ANSWER = {
  enabled: true,
  sessions: [
    { id: 's2', member_id: 'ann', member: 'Ann Member', created_at: 1795900000, last_seen_at: 1795903000, expires_at: 1795990000 },
    { id: 's1', member_id: 'ann', member: 'Ann Member', created_at: 1795800000, last_seen_at: 1795903600, expires_at: 1795990000 },
    { id: 's3', member_id: 'olive', member: '', created_at: 1795900000, last_seen_at: 1795900000, expires_at: 1795990000 },
  ],
  passkeys: [{ id: 'p1', member_id: 'olive', member: 'Olive Owner', label: "Olive's laptop", created_at: '2026-11-01 10:00:00', last_used_at: null }],
};

test('M1: the sign-ins are read per member, the most recently used session first', () => {
  const login = parseLogin(ANSWER);
  assert.equal(login?.enabled, true);
  assert.deepEqual(login?.sessions.map((s) => s.id), ['s1', 's2', 's3']);
  // A member without a name is shown by id.
  assert.equal(login?.sessions[2]?.member, 'olive');
  assert.deepEqual(login?.passkeys, [{ id: 'p1', memberId: 'olive', member: 'Olive Owner', label: "Olive's laptop", created: '2026-11-01 10:00:00' }]);
  assert.deepEqual(login?.members, [{ id: 'ann', name: 'Ann Member', sessions: 2 }, { id: 'olive', name: 'olive', sessions: 1 }]);
  for (const raw of [null, {}, 'x', { sessions: 'x' }]) assert.equal(parseLogin(raw), null);
  assert.deepEqual(parseLogin({ sessions: [{ id: '' }, 'x', { id: 'a' }], passkeys: [{ id: 'p', label: 7 }] })?.passkeys, [{ id: 'p', memberId: '', member: '', label: 'Unnamed passkey', created: '' }]);
});

test('M1: the summary and the last-seen time are said in plain words', () => {
  assert.equal(loginSummary(parseLogin(ANSWER)!), '3 active sessions of 2 members, 1 passkey.');
  assert.equal(loginSummary(parseLogin({ enabled: false, sessions: [], passkeys: [] })!), 'The Command Center login is switched off. Nobody is signed in.');
  assert.equal(loginSummary(parseLogin({ enabled: true, sessions: [], passkeys: [] })!), 'Nobody is signed in.');
  const now = 1795903600 * 1000;
  assert.equal(seen(1795903600, now), 'just now');
  assert.equal(seen(1795903600 - 300, now), '5 minutes ago');
  assert.equal(seen(1795903600 - 7200, now), '2 hours ago');
  assert.equal(seen(1795903600 - 3 * 86400, now), '3 days ago');
  assert.equal(seen(0, now), 'unknown');
});

test('M1: every question says who is signed out or what is removed', () => {
  const login = parseLogin(ANSWER)!;
  assert.deepEqual(sessionAsk(login.sessions[0]!), { title: 'End this session of Ann Member?', message: 'That browser is signed out of the Command Center at once. Other sessions of Ann Member stay.', confirm: 'End session' });
  assert.deepEqual(memberAsk(login.members[0]!), { title: 'Sign Ann Member out everywhere?', message: 'All 2 sessions of Ann Member in the Command Center end at once.', confirm: 'Sign out everywhere' });
  assert.equal(memberAsk({ id: 'olive', name: 'olive', sessions: 1 }).message, 'The one session of olive in the Command Center ends at once.');
  assert.deepEqual(passkeyAsk(login.passkeys[0]!), { title: "Remove the passkey Olive's laptop?", message: 'Olive Owner can no longer sign in to the Command Center with it. A new passkey can only be added in the Command Center itself.', confirm: 'Remove passkey' });
});
