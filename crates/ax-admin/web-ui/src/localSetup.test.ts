import assert from 'node:assert/strict';
import { test } from 'node:test';
import { CONFIG_PATH, DEFAULT_PORT, configTemplate, setupSteps } from './localSetup.ts';

test('the configuration template has the shape the remote server accepts', () => {
  const config = JSON.parse(configTemplate());
  assert.equal(config.oauth.built_in, true);
  // The built-in sign-in endpoints must sit under the public origin.
  assert.equal(config.oauth.issuer, `${config.public_url}/oauth`);
  assert.equal(config.oauth.jwks_uri, `${config.public_url}/oauth/jwks`);
  const [project] = config.projects;
  assert.ok(project.subjects.length > 0);
  const [key] = config.api_keys;
  // An admin key must also have write access, and only grant listed projects.
  assert.equal(key.admin, true);
  assert.equal(key.write, true);
  assert.deepEqual(key.projects, [project.id]);
  assert.deepEqual(Object.keys(config).sort(), ['api_keys', 'oauth', 'projects', 'public_url']);
});

test('every step that runs something can be copied, and start uses the saved configuration and a fixed port', () => {
  const steps = setupSteps();
  assert.equal(steps.length, 5);
  for (const step of steps.slice(0, 4)) assert.ok(step.code.length > 0, step.title);
  const start = (steps[3]?.code ?? []).map((c) => c.value).join('\n');
  assert.ok(start.includes(`--config ${CONFIG_PATH}`));
  assert.ok(start.includes(`--port ${DEFAULT_PORT}`));
  const key = (steps[1]?.code ?? []).map((c) => c.value).join('\n');
  assert.ok(key.includes('openssl rand -hex 32'));
  assert.ok(key.includes('RandomNumberGenerator'));
  assert.ok(!key.includes('Get-Random'), 'a key must come from a cryptographic generator');
});
