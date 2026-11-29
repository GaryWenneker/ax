import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  credentialWithheld, parseCandidates, parseInterfaces, parseStatus, primaryArguments, primaryProblem, reach, replicaArguments,
  replicaProblem, shownCredential, stateOf, type NodeStatus, type PrimaryForm, type ReplicaForm,
} from './replicationModel.ts';

const SETTINGS = { role: 'primary', cluster_id: 'cluster_1', node_id: 'n-1', project_id: 'project_1', primary_url: null, port: 9070, advertise: 'http://192.168.1.20:9070', enabled: true };
const ANSWER = {
  text: 'Replication is running',
  settings: SETTINGS,
  running: true,
  active_replicas: 2,
  sync: null,
  runtime_error: null,
  safety: { memories: 12, rules: 3, skills: 4, review_required: false, sync_failed: false },
  available: true,
  can: { credential: true, replica: true },
};

const status = (change: Record<string, unknown> = {}): NodeStatus => {
  const parsed = parseStatus({ ...ANSWER, ...change });
  assert.ok(parsed);
  return parsed;
};
const PRIMARY: PrimaryForm = { address: '', port: '', clusterId: '', projectId: '' };
const REPLICA: ReplicaForm = { primaryUrl: 'https://ax.example.com', token: 'x'.repeat(32), port: '', clusterId: '', projectId: '' };

test('a status answer is read with its settings, state and what the caller may do', () => {
  const parsed = status();
  assert.deepEqual(parsed.settings, { role: 'primary', clusterId: 'cluster_1', nodeId: 'n-1', projectId: 'project_1', primaryUrl: null, port: 9070, advertise: 'http://192.168.1.20:9070', enabled: true });
  assert.equal(parsed.running, true);
  assert.equal(parsed.activeReplicas, 2);
  assert.deepEqual(parsed.counts, { memories: 12, rules: 3, skills: 4 });
  assert.deepEqual(parsed.can, { credential: true, replica: true });
  assert.equal(parsed.problem, null);
  // Not set up.
  assert.equal(status({ settings: null, running: false }).settings, null);
  // A replica with its last sync.
  const replica = status({ settings: { ...SETTINGS, role: 'replica', primary_url: 'https://ax.example.com', advertise: null }, sync: { status: 'unchanged' } });
  assert.equal(replica.settings?.role, 'replica');
  assert.equal(replica.sync, 'unchanged');
});

test('anything that is not a status answer is refused, and odd values grant nothing', () => {
  for (const raw of [null, 'text', [], {}, { running: true }, { settings: null }, { settings: null, running: 'yes' }, { settings: 'x', running: true }, { settings: { role: 'boss' }, running: true }]) {
    assert.equal(parseStatus(raw), null);
  }
  const odd = status({ can: { credential: 'yes', replica: 1 }, active_replicas: -3, safety: { memories: 'many', review_required: 'true' }, runtime_error: 7 });
  assert.deepEqual(odd.can, { credential: false, replica: false });
  assert.equal(odd.activeReplicas, 0);
  assert.deepEqual(odd.counts, { memories: 0, rules: 0, skills: 0 });
  assert.equal(odd.reviewRequired, false);
  assert.equal(odd.problem, null);
  assert.deepEqual(status({ can: undefined }).can, { credential: false, replica: false });
});

test('interfaces and discovered Primaries are read; other roles are dropped', () => {
  assert.deepEqual(parseInterfaces({ interfaces: [{ name: 'en0', address: '192.168.1.20', loopback: false }, { address: '127.0.0.1', loopback: true }, { name: 'x' }, 'no'] }), [
    { name: 'en0', address: '192.168.1.20', loopback: false },
    { name: '127.0.0.1', address: '127.0.0.1', loopback: true },
  ]);
  assert.deepEqual(parseInterfaces(null), []);
  const found = { found: { candidates: [
    { role: 'primary', node_id: 'p', cluster_id: 'c', advertised_url: 'http://192.168.1.9:9070', project_ids: ['a', 7], trusted: false },
    { role: 'replica', node_id: 'r', cluster_id: 'c', advertised_url: 'http://192.168.1.10:9070' },
    { role: 'primary', node_id: 'no-url' },
  ] } };
  assert.deepEqual(parseCandidates(found), [{ nodeId: 'p', clusterId: 'c', url: 'http://192.168.1.9:9070', projectIds: ['a'] }]);
  assert.deepEqual(parseCandidates({ candidates: [] }), []);
  assert.deepEqual(parseCandidates({}), []);
});

test('a credential is read only from where the server puts it', () => {
  assert.equal(shownCredential({ credential: { token: 'secret' } }), 'secret');
  for (const raw of [ANSWER, null, { credential: null }, { credential: 'secret' }, { credential: { token: '' } }, { token: 'secret' }]) {
    assert.equal(shownCredential(raw), null);
  }
  assert.equal(credentialWithheld({ credential_withheld: true }), true);
  assert.equal(credentialWithheld({ credential_withheld: 'true' }), false);
  assert.equal(credentialWithheld(ANSWER), false);
});

test('a Primary form is checked before the request', () => {
  assert.equal(primaryProblem(PRIMARY), null);
  assert.equal(primaryProblem({ ...PRIMARY, port: '9070' }), null);
  assert.equal(primaryProblem({ ...PRIMARY, port: '1024' }), null);
  assert.equal(primaryProblem({ ...PRIMARY, port: '65535' }), null);
  assert.equal(primaryProblem({ ...PRIMARY, port: '1023' }), 'Use a port from 1024 to 65535.');
  assert.equal(primaryProblem({ ...PRIMARY, port: '65536' }), 'Use a port from 1024 to 65535.');
  assert.equal(primaryProblem({ ...PRIMARY, port: '90a' }), 'Enter a port number, or leave it empty for a free port.');
  assert.equal(primaryProblem({ ...PRIMARY, port: '-1' }), 'Enter a port number, or leave it empty for a free port.');
  // An address for other nodes needs a fixed port.
  assert.equal(primaryProblem({ ...PRIMARY, address: '192.168.1.20' }), 'Enter a port: other nodes connect to this address.');
  assert.equal(primaryProblem({ ...PRIMARY, address: '192.168.1.20', port: '9070' }), null);
  assert.equal(primaryProblem({ ...PRIMARY, clusterId: 'my cluster' }), 'Use letters, digits, - and _ for the cluster.');
  assert.equal(primaryProblem({ ...PRIMARY, projectId: 'a/b' }), 'Use letters, digits, - and _ for the project.');
  assert.equal(primaryProblem({ ...PRIMARY, clusterId: ' team_1 ', projectId: 'web-app' }), null);
});

test('a Replica form needs an address and the whole credential', () => {
  assert.equal(replicaProblem(REPLICA), null);
  assert.equal(replicaProblem({ ...REPLICA, primaryUrl: ' ' }), 'Enter the address of the Primary.');
  for (const bad of ['ax.example.com', 'ftp://ax.example.com', 'not a url']) {
    assert.match(replicaProblem({ ...REPLICA, primaryUrl: bad }) ?? '', /as a URL/, bad);
  }
  assert.equal(replicaProblem({ ...REPLICA, primaryUrl: 'https://me:pw@ax.example.com' }), 'Leave user name and password out of the address.');
  assert.equal(replicaProblem({ ...REPLICA, token: '' }), 'Enter the replication credential of the Primary.');
  assert.match(replicaProblem({ ...REPLICA, token: 'x'.repeat(31) }) ?? '', /at least 32 characters/);
  assert.equal(replicaProblem({ ...REPLICA, port: '80' }), 'Use a port from 1024 to 65535.');
  assert.equal(replicaProblem({ ...REPLICA, primaryUrl: 'http://192.168.1.9:9070' }), null);
  // No message ever repeats the credential.
  const secret = 'short-secret';
  assert.ok(!(replicaProblem({ ...REPLICA, token: secret }) ?? '').includes(secret));
});

test('only what was filled in is sent, and the address becomes the advertised URL', () => {
  assert.deepEqual(primaryArguments(PRIMARY), { action: 'start', role: 'primary', port: 0 });
  assert.deepEqual(primaryArguments({ address: '192.168.1.20', port: ' 9070 ', clusterId: ' team ', projectId: '' }), { action: 'start', role: 'primary', port: 9070, advertise: 'http://192.168.1.20:9070', cluster_id: 'team' });
  assert.equal(primaryArguments({ ...PRIMARY, address: 'fd00::1', port: '9070' }).advertise, 'http://[fd00::1]:9070');
  assert.deepEqual(replicaArguments({ ...REPLICA, primaryUrl: ' https://ax.example.com ', token: ` ${'x'.repeat(32)} ` }), { action: 'start', role: 'replica', primary_url: 'https://ax.example.com', token: 'x'.repeat(32), port: 0 });
  assert.deepEqual(replicaArguments({ ...REPLICA, port: '9071', projectId: 'web' }), { action: 'start', role: 'replica', primary_url: 'https://ax.example.com', token: 'x'.repeat(32), port: 9071, project_id: 'web' });
});

test('the state of the node is one clear word, worst news first', () => {
  assert.equal(stateOf(status({ settings: null, running: false })).label, 'not set up');
  assert.equal(stateOf(status()).label, 'running');
  assert.equal(stateOf(status()).tone, 'ok');
  assert.equal(stateOf(status({ running: false })).label, 'stopped');
  assert.equal(stateOf(status({ safety: { sync_failed: true } })).label, 'sync failed');
  assert.equal(stateOf(status({ safety: { review_required: true } })).label, 'review needed');
  // A stopped node is stopped, whatever its last sync said.
  assert.equal(stateOf(status({ running: false, safety: { sync_failed: true } })).label, 'stopped');
  assert.equal(stateOf(status({ runtime_error: 'Replication credential unavailable' })).label, 'needs attention');
  assert.equal(stateOf(status({ runtime_error: 'x' })).tone, 'danger');
});

test('reach says who can connect', () => {
  assert.equal(reach(status().settings!), 'Reachable at http://192.168.1.20:9070');
  assert.equal(reach({ ...status().settings!, advertise: null }), 'This computer only, port 9070');
  assert.equal(reach({ ...status().settings!, role: 'replica', primaryUrl: 'https://ax.example.com' }), 'Follows https://ax.example.com');
  assert.equal(reach({ ...status().settings!, role: 'replica', primaryUrl: null }), 'Follows a Primary');
});
