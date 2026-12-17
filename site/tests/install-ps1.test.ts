import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import test from 'node:test';

// install.ps1 is the old install address. It no longer installs anything itself: it
// downloads install-slim.ps1 and runs it, so a machine on the full ax moves to the
// headless ax. These tests check that contract; install-slim.ps1 has its own tests.
const installer = fileURLToPath(new URL('../../install.ps1', import.meta.url));
const published = fileURLToPath(new URL('../public/install.ps1', import.meta.url));
const pwsh = spawnSync('pwsh', ['-NoProfile', '-Command', '$PSVersionTable.PSVersion.Major'], { encoding: 'utf8' });
const skip = pwsh.status === 0 ? false : 'pwsh is not installed';

test('published and repository PowerShell installers match', () => {
  assert.equal(readFileSync(installer, 'utf8'), readFileSync(published, 'utf8'));
});

test('install.ps1 runs install-slim.ps1 from getax by default', () => {
  const text = readFileSync(installer, 'utf8');
  assert.match(text, /'https:\/\/getax\.wenneker\.io\/install-slim\.ps1'/);
  assert.match(text, /AX_INSTALL_SLIM_URL/);
});

test('install.ps1 never exits, so `irm | iex` does not close the caller window', () => {
  const code = readFileSync(installer, 'utf8').split('\n').filter((l) => !l.trimStart().startsWith('#'));
  for (const line of code) assert.doesNotMatch(line, /\bexit\b/i, line);
});

test('install.ps1 never writes GitHub tokens to the User or Machine environment', () => {
  const text = readFileSync(installer, 'utf8');
  assert.doesNotMatch(text, /SetEnvironmentVariable\(/);
  assert.doesNotMatch(text, /GITHUB_TOKEN|GH_TOKEN/);
});

/** Serves `body` as install-slim.ps1 (404 for null) and runs install.ps1 against it. */
async function runShim(body: string | null) {
  const server = createServer((_req, res) => {
    if (body === null) { res.writeHead(404).end('not found'); return; }
    res.writeHead(200, { 'content-type': 'text/plain' }).end(body);
  });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address() as AddressInfo;
  const root = mkdtempSync(join(tmpdir(), 'ax-ps1-shim-'));
  try {
    const script = join(root, 'run.ps1');
    writeFileSync(script, `${readFileSync(installer, 'utf8')}\nWrite-Host 'CALLER-STILL-RUNNING'\n`);
    return await new Promise<{ status: number | null; stdout: string; stderr: string }>((resolve) => {
      const child = spawn('pwsh', ['-NoProfile', '-NonInteractive', '-File', script], {
        env: { ...process.env, AX_INSTALL_SLIM_URL: `http://127.0.0.1:${port}/install-slim.ps1` },
      });
      let stdout = '';
      let stderr = '';
      child.stdout.on('data', (d) => { stdout += d; });
      child.stderr.on('data', (d) => { stderr += d; });
      const timer = setTimeout(() => child.kill(), 60_000);
      child.on('close', (status) => { clearTimeout(timer); resolve({ status, stdout, stderr }); });
    });
  } finally {
    server.close();
    rmSync(root, { recursive: true, force: true });
  }
}

test('install.ps1 runs the downloaded installer in the same session', { skip }, async () => {
  const result = await runShim("$axShimProbe = 'set-by-slim'\nWrite-Host \"SLIM-RAN $axShimProbe\"\n");
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /full ax is no longer distributed/);
  assert.match(result.stdout, /SLIM-RAN set-by-slim/);
  assert.match(result.stdout, /install-admin\.ps1/, 'the user is pointed at the ax-admin installer');
  assert.match(result.stdout, /CALLER-STILL-RUNNING/, 'the caller keeps running after the install');
});

test('a failed download of install-slim.ps1 is reported and does not close the caller', { skip }, async () => {
  const result = await runShim(null);
  assert.match(result.stderr + result.stdout, /404|not found/i);
  assert.doesNotMatch(result.stdout, /SLIM-RAN/);
  assert.match(result.stdout, /CALLER-STILL-RUNNING/);
});
