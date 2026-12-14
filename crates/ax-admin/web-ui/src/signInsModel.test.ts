import assert from 'node:assert/strict';
import { test } from 'node:test';
import { accessOf, decisionAsk, decisionsFor, expiryText, otherAddressNote, parseSignIns, signInUrlOf, signInsSummary, type SignIn } from './signInsModel.ts';

const ANSWER = {
  count: 4,
  pending: 1,
  requests: [
    { id: 'r-old', clientName: 'Old IDE', scope: 'ax:context', status: 'expired', expires: 100, revoked: false, redirectUri: 'http://127.0.0.1:1/cb' },
    { id: 'r-use', clientName: 'Desk', scope: 'ax:context ax:write', status: 'delivered', expires: 900, revoked: false, redirectUri: 'http://127.0.0.1:2/cb' },
    { id: 'r-gone', clientName: 'Phone', scope: 'ax:context', status: 'delivered', expires: 950, revoked: true, redirectUri: '' },
    { id: 'r-new', clientName: 'Laptop IDE', scope: 'ax:context', status: 'pending', expires: 1000, revoked: false, redirectUri: 'http://127.0.0.1:3/cb' },
  ],
};

const row = (id: string): SignIn => parseSignIns(ANSWER)!.find((r) => r.id === id)!;

test('an ax_sign_ins answer is read: waiting first, a revoked one is revoked whatever its state', () => {
  const rows = parseSignIns(ANSWER)!;
  assert.deepEqual(rows.map((r) => [r.id, r.status]), [['r-new', 'pending'], ['r-use', 'delivered'], ['r-gone', 'revoked'], ['r-old', 'expired']]);
  assert.deepEqual(rows[0], { id: 'r-new', client: 'Laptop IDE', access: 'Read', status: 'pending', expires: 1000, redirect: 'http://127.0.0.1:3/cb' });
  assert.equal(rows[1]?.access, 'Read & write');
  assert.deepEqual(parseSignIns({ requests: [] }), []);
});

test('anything else is refused, and odd rows are read safely', () => {
  for (const raw of [null, undefined, 'text', [], {}, { requests: {} }, { count: 1 }]) assert.equal(parseSignIns(raw), null);
  assert.deepEqual(
    parseSignIns({ requests: [{ id: '' }, 'x', { id: 'a', status: 'granted', expires: 'soon', revoked: 'yes', scope: 7 }] }),
    // An unknown state allows nothing, and truthy is not revoked.
    [{ id: 'a', client: 'Unnamed client', access: 'Nothing', status: 'unknown', expires: 0, redirect: '' }],
  );
});

test('a scope the page does not know is shown as it is, never as less than it is', () => {
  assert.equal(accessOf('ax:context'), 'Read');
  assert.equal(accessOf('ax:write ax:context'), 'Read & write');
  assert.equal(accessOf('ax:context ax:admin'), 'ax:context ax:admin');
  assert.equal(accessOf(''), 'Nothing');
});

test('each state allows only its own decisions', () => {
  assert.deepEqual(decisionsFor(row('r-new')), ['approve', 'deny']);
  assert.deepEqual(decisionsFor(row('r-use')), ['revoke']);
  assert.deepEqual(decisionsFor(row('r-gone')), ['remove']);
  assert.deepEqual(decisionsFor(row('r-old')), ['remove']);
  assert.deepEqual(decisionsFor({ ...row('r-new'), status: 'approved' }), ['revoke']);
  assert.deepEqual(decisionsFor({ ...row('r-new'), status: 'denied' }), ['remove']);
  assert.deepEqual(decisionsFor({ ...row('r-new'), status: 'unknown' }), []);
});

test('approving asks first and names the request ID to match; deny and remove do not ask', () => {
  const ask = decisionAsk(row('r-new'), 'approve', 'Production')!;
  assert.match(ask.message, /r-new/);
  assert.match(ask.message, /read access to Production/);
  assert.match(ask.message, /does not check it/);
  assert.equal(ask.label, 'Approve sign-in');
  assert.match(decisionAsk(row('r-use'), 'revoke', 'Production')!.message, /sign in again/);
  assert.equal(decisionAsk(row('r-new'), 'deny', 'Production'), null);
  assert.equal(decisionAsk(row('r-old'), 'remove', 'Production'), null);
});

test('the summary counts what waits', () => {
  assert.equal(signInsSummary([]), 'Nobody has signed in with a browser yet.');
  assert.equal(signInsSummary(parseSignIns(ANSWER)!), '4 sign-ins, 1 waiting for a decision.');
  assert.equal(signInsSummary([row('r-use')]), '1 sign-in, none waiting.');
});

test('an expiry is said from now', () => {
  const now = 1_000_000;
  assert.equal(expiryText(1000 + 45, now), 'in 45 s');
  assert.equal(expiryText(1000 + 600, now), 'in 10 min');
  assert.equal(expiryText(1000 - 7200, now), '2 h ago');
  assert.equal(expiryText(1000 + 3 * 86400, now), 'in 3 d');
  assert.equal(expiryText(0, now), '');
});

test('the address a client signs in at is read from the answer', () => {
  assert.equal(signInUrlOf({ requests: [], signInUrl: 'https://localhost/projects/poc/mcp' }), 'https://localhost/projects/poc/mcp');
  // An older server does not say.
  assert.equal(signInUrlOf({ requests: [] }), '');
  assert.equal(signInUrlOf({ signInUrl: 7 }), '');
  assert.equal(signInUrlOf(null), '');
});

test('a connection at another address than the sign-in address is explained', () => {
  const note = otherAddressNote('https://localhost/projects/poc/mcp', 'http://127.0.0.1:7081/projects/poc/mcp');
  assert.ok(note);
  for (const part of ['https://localhost/projects/poc/mcp', 'http://127.0.0.1:7081', 'API key', 'public_url']) {
    assert.ok(note.includes(part), part);
  }
  // The same address, whatever the path: nothing to explain.
  assert.equal(otherAddressNote('https://ax.example.com/projects/poc/mcp', 'https://ax.example.com/projects/poc/mcp'), null);
  assert.equal(otherAddressNote('https://ax.example.com/projects/poc/mcp', 'https://ax.example.com:443/projects/other/mcp'), null);
  // Unknown on either side: no claim.
  assert.equal(otherAddressNote('', 'http://127.0.0.1:7081/projects/poc/mcp'), null);
  assert.equal(otherAddressNote('https://localhost/projects/poc/mcp', 'not a url'), null);
});
