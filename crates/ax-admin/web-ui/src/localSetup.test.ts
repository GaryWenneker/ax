import assert from 'node:assert/strict';
import { test } from 'node:test';
import { CONFIG_PATH, CONFIG_PATH_WINDOWS, DEFAULT_PORT, setupSteps } from './localSetup.ts';

test('the steps index, create the configuration with ax mcp remote init, start on a fixed port and connect', () => {
  const steps = setupSteps();
  assert.equal(steps.length, 4);
  for (const step of steps.slice(0, 3)) assert.ok(step.code.length > 0, step.title);
  const init = (steps[1]?.code ?? []).map((c) => c.value);
  assert.deepEqual(init, [
    `ax mcp remote init --config ${CONFIG_PATH}`,
    `ax mcp remote init --config ${CONFIG_PATH_WINDOWS}`,
  ]);
  const start = (steps[2]?.code ?? []).map((c) => c.value).join('\n');
  assert.ok(start.includes(`--config ${CONFIG_PATH}`));
  assert.ok(start.includes(`--config ${CONFIG_PATH_WINDOWS}`));
  assert.ok(start.includes(`--port ${DEFAULT_PORT}`));
  // No hand-made keys or hand-written JSON any more.
  const all = steps.flatMap((s) => s.code.map((c) => c.value)).join('\n');
  assert.ok(!all.includes('openssl') && !all.includes('sha256'), all);
  assert.match(steps[3]?.text ?? '', new RegExp(`127\\.0\\.0\\.1:${DEFAULT_PORT}/projects/`));
});
