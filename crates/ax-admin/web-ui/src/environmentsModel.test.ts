import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { EnvStatus, LocalEnvironment } from './api.ts';
import { actionsFor, connectTarget, healthText, ordered, stateBadge, uptime } from './environmentsModel.ts';

const STOPPED: EnvStatus = { state: 'stopped', pid: null, program: null, command: null, cwd: null, uptimeSecs: null, version: null, health: null, healthError: 'Connection refused', managed: null, startedHere: false, config: null, log: null };
const RUNNING: EnvStatus = { ...STOPPED, state: 'running', pid: 42, health: 200, healthError: null, uptimeSecs: 3725 };

function env(over: Partial<LocalEnvironment>): LocalEnvironment {
  return { id: 'e1', name: 'scratch', folder: '/tmp/s', port: 7291, config: '/tmp/s/.ax/remote-mcp.json', configExists: true, folderExists: true, status: STOPPED, connections: [], projects: [], ...over };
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
