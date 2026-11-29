import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { test } from 'node:test';
import { E2E_SPECS, e2eBackend, specsForBackend } from '../../e2e/backends.ts';

const e2eDir = new URL('../../e2e/', import.meta.url);
const specFiles = readdirSync(e2eDir).filter((f) => f.endsWith('.spec.ts')).sort();

test('every e2e spec names exactly one backend', () => {
  const listed = Object.keys(E2E_SPECS).sort();
  assert.deepEqual(listed, specFiles, 'add a new spec to e2e/backends.ts, remove a deleted one');
});

test('the default backend is the mocked one and runs only mocked specs', () => {
  assert.equal(e2eBackend(undefined), 'mocked');
  assert.equal(e2eBackend(''), 'mocked');
  assert.equal(e2eBackend('live'), 'live');
  assert.equal(e2eBackend('all'), 'all');
  assert.throws(() => e2eBackend('staging'), /AX_E2E_BACKEND/);
  const mocked = specsForBackend('mocked');
  assert.ok(mocked.length > 0);
  assert.ok(mocked.every((f) => E2E_SPECS[f] === 'mocked'));
  assert.deepEqual([...specsForBackend('all')].sort(), specFiles);
});

test('specs that write to the project they run against are live, never mocked', () => {
  for (const file of ['memory-files.spec.ts', 'vault-folders.spec.ts']) {
    assert.equal(E2E_SPECS[file], 'live', file);
  }
});

test('a mocked spec routes every API call it makes', () => {
  for (const file of specsForBackend('mocked')) {
    const source = readFileSync(new URL(file, e2eDir), 'utf8');
    // Pure-logic specs that never open a page need no routes.
    if (!/page\.goto\(/.test(source)) continue;
    assert.match(source, /\.route\(|\bmockApi\(/, `${file} opens a page but mocks no API`);
  }
});

test('CI runs the mocked backend from this list, not a second hand-kept list', () => {
  const ci = readFileSync(new URL('../../../../../.github/workflows/ci.yml', import.meta.url), 'utf8');
  const lines = ci.slice(ci.indexOf('name: Test pages against mocked APIs')).split('\n');
  // The step ends at the next step, job or key indented 6 spaces or less.
  const end = lines.findIndex((line, i) => i > 0 && /^\s{0,6}\S/.test(line));
  const run = lines.slice(0, end === -1 ? undefined : end).join('\n');
  assert.match(run, /npm run test:e2e -- --project=desktop-chrome\s*$/m);
  assert.doesNotMatch(run, /\.spec\.ts/);
});
