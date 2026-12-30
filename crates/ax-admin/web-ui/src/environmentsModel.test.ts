import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { EnvStatus, LocalEnvironment } from './api.ts';
import { actionsFor, connectTarget, dueProjects, dueRequest, dueText, environmentFor, healthText, localPort, metaOf, ordered, splitStopped, stateBadge, stateSentence, uptime, useLabel } from './environmentsModel.ts';

const STOPPED: EnvStatus = { state: 'stopped', pid: null, program: null, command: null, cwd: null, uptimeSecs: null, version: null, health: null, healthError: 'Connection refused', managed: null, startedHere: false, config: null, log: null };
const RUNNING: EnvStatus = { ...STOPPED, state: 'running', pid: 42, health: 200, healthError: null, uptimeSecs: 3725 };

function env(over: Partial<LocalEnvironment>): LocalEnvironment {
  return { id: 'e1', name: 'scratch', folder: '/tmp/s', port: 7291, config: '/tmp/s/.ax/remote-mcp.json', configExists: true, folderExists: true, initialized: true, initDue: null, status: STOPPED, connections: [], projects: [], ...over };
}

test('uptime reads as days, hours, minutes or seconds', () => {
  assert.equal(uptime(null), '—');
  assert.equal(uptime(12), '12 s');
  assert.equal(uptime(240), '4 min');
  assert.equal(uptime(3725), '1 h 2 min');
  assert.equal(uptime(3 * 86400 + 4 * 3600), '3 d 4 h');
});

test('status and health read as badges and text', () => {
  assert.equal(stateBadge(RUNNING).label, 'Running');
  assert.equal(stateBadge(STOPPED).tone, 'muted');
  assert.equal(stateBadge({ ...STOPPED, state: 'other' }).label, 'Port in use');
  assert.equal(healthText(RUNNING), '200');
  assert.equal(healthText(STOPPED), 'Connection refused');
});

test('a stopped environment can be started, a running one stopped and restarted', () => {
  assert.deepEqual(actionsFor(env({})), { start: true, stop: false, restart: false, managed: false });
  assert.deepEqual(actionsFor(env({ status: RUNNING })), { start: false, stop: true, restart: true, managed: false });
});

test('a managed ax and another program are never stopped from here', () => {
  const managed = env({ status: { ...RUNNING, managed: { by: 'launchd', name: 'dev.ax.remote-local', axStack: true, uid: 501 } } });
  assert.deepEqual(actionsFor(managed), { start: false, stop: false, restart: false, managed: true });
  assert.deepEqual(actionsFor(env({ status: { ...RUNNING, state: 'other' } })), { start: false, stop: false, restart: false, managed: false });
  assert.deepEqual(actionsFor(env({ id: null, status: RUNNING })), { start: false, stop: false, restart: false, managed: false });
});

test('switching uses a saved connection, or adds one for a running project', () => {
  assert.deepEqual(connectTarget(env({ connections: [{ id: 'c', name: 'x', url: 'u', active: true }] })), { kind: 'active' });
  assert.deepEqual(connectTarget(env({ connections: [{ id: 'c', name: 'x', url: 'u', active: false }] })), { kind: 'use', id: 'c' });
  assert.deepEqual(connectTarget(env({ status: RUNNING, projects: [{ name: 'p', url: 'http://127.0.0.1:7291/projects/p/mcp', projectId: 'p' }] })), { kind: 'add', url: 'http://127.0.0.1:7291/projects/p/mcp' });
  assert.deepEqual(connectTarget(env({})), { kind: 'none' });
});

test('saved environments come first', () => {
  const list = ordered([env({ id: null, name: 'a', port: 1 }), env({ name: 'b' }), env({ name: 'a2' })]);
  assert.deepEqual(list.map((e) => e.name), ['a2', 'b', 'a']);
});

test('localPort reads loopback addresses only', () => {
  assert.equal(localPort('http://127.0.0.1:7444/projects/p/mcp'), 7444);
  assert.equal(localPort('http://localhost:7081/mcp'), 7081);
  assert.equal(localPort('https://ax.example.com/mcp'), null);
  assert.equal(localPort('not a url'), null);
});

test('environmentFor prefers the linked environment, then the port', () => {
  const linked = env({ id: 'a', port: 7500, connections: [{ id: 'c1', name: 'A', url: 'http://127.0.0.1:7500/mcp', active: true }] });
  const byPort = env({ id: 'b', port: 7444 });
  const list = { host: undefined as never, file: null, environments: [linked, byPort], found: [], suggestedPort: null };
  assert.equal(environmentFor(list, { id: 'c1', url: 'http://127.0.0.1:9999/mcp' })?.id, 'a');
  assert.equal(environmentFor(list, { id: 'c2', url: 'http://127.0.0.1:7444/mcp' })?.id, 'b');
  assert.equal(environmentFor(list, { id: 'c3', url: 'https://remote.example/mcp' }), null);
  assert.equal(environmentFor(null, { id: 'c1', url: 'x' }), null);
});

test('a running ax that is not in the list yet still answers for its connection', () => {
  const announced = env({ id: null, name: '127.0.0.1:7081 / ax (this computer)', port: 7081, status: RUNNING, connections: [{ id: 'c1', name: '127.0.0.1 / ax', url: 'http://127.0.0.1:7081/projects/ax/mcp', active: true }] });
  const other = env({ id: null, port: 7181, status: RUNNING });
  const list = { host: undefined as never, file: null, environments: [], found: [other, announced], suggestedPort: null };
  assert.equal(environmentFor(list, { id: 'c1', url: 'http://127.0.0.1:7081/projects/ax/mcp' })?.port, 7081, 'linked by its connection');
  assert.equal(environmentFor(list, { id: 'c9', url: 'http://127.0.0.1:7181/projects/p/mcp' })?.port, 7181, 'by its port');
  const saved = env({ id: 's', port: 7081 });
  assert.equal(environmentFor({ ...list, environments: [saved] }, { id: 'c1', url: 'http://127.0.0.1:7081/projects/ax/mcp' })?.id, 's', 'a saved one on the port comes first');
});

test('a row that does not run says so in one plain sentence', () => {
  assert.equal(stateSentence(env({ status: RUNNING })), null);
  assert.equal(stateSentence(env({})), 'Not running. Start it to serve port 7291.');
  assert.equal(stateSentence(env({ initialized: false })), 'Not running. Initialize the folder first; then it can start.');
  assert.equal(stateSentence(env({ id: null })), 'Not running. It announced itself earlier, but nothing answers on port 7291 now.');
  assert.equal(stateSentence(env({ status: { ...RUNNING, state: 'unhealthy', health: 503 } })), 'It listens on port 7291, but its health check answered 503.');
  assert.equal(stateSentence(env({ status: { ...RUNNING, state: 'other' } })), 'Another program holds port 7291.');
});

test('the meta row lists what is known about a process, and nothing for a stopped one', () => {
  assert.deepEqual(metaOf({ ...RUNNING, version: 'ax 2026.11.0' }), [
    { label: 'PID', value: '42' },
    { label: 'Version', value: 'ax 2026.11.0' },
    { label: 'Up', value: '1 h 2 min' },
    { label: 'Health', value: '200' },
  ]);
  assert.deepEqual(metaOf({ ...RUNNING, uptimeSecs: null, version: null }).map((m) => m.label), ['PID', 'Health']);
  assert.deepEqual(metaOf(STOPPED), []);
});

test('stopped rows are split off below the ones that run', () => {
  const { live, stopped } = splitStopped([env({ name: 'a' }), env({ name: 'b', status: RUNNING }), env({ name: 'c', status: { ...RUNNING, state: 'other' } })]);
  assert.deepEqual(live.map((e) => e.name), ['b', 'c']);
  assert.deepEqual(stopped.map((e) => e.name), ['a']);
});

test('switching reads the same with and without a saved connection; the dialog one ends in an ellipsis', () => {
  assert.equal(useLabel({ kind: 'use', id: 'c' }), 'Use in AX Admin');
  assert.equal(useLabel({ kind: 'add', url: 'u' }), 'Use in AX Admin…');
  assert.equal(useLabel({ kind: 'none' }), null);
  assert.equal(useLabel({ kind: 'active' }), null);
});

test('a project whose ax init is due is listed once, and re-run without changing its choices', () => {
  const due = { last: '2026.13.14', version: '2026.14.0' };
  const list = {
    host: {} as never, file: null, suggestedPort: null,
    environments: [env({ initDue: due }), env({ id: 'e2', name: 'current', folder: '/tmp/c' })],
    found: [env({ id: null, initDue: due }), env({ id: null, name: 'other', folder: '/tmp/o', initDue: { ...due, last: null } })],
  };
  assert.deepEqual(dueProjects(list).map((e) => e.folder), ['/tmp/s', '/tmp/o']);
  assert.deepEqual(dueProjects(null), []);
  assert.equal(dueText(due), 'last initialized with 2026.13.14');
  assert.equal(dueText({ ...due, last: null }), 'no version recorded yet');
  const request = dueRequest('/tmp/s');
  assert.equal(request.mode, undefined);
  assert.equal(request.hooks, undefined);
  assert.equal(request.profile, 'existing');
  assert.equal(request.servePort, null);
});
