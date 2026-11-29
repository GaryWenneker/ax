import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import test from 'node:test';

// The full ax is no longer distributed. `install.sh` and `install.ps1` stay at their old
// addresses as notices that install nothing and name the installers of headless ax and
// ax-admin. The installers that install something are tested by scripts/test-install-*.sh.
const repo = (name: string) => fileURLToPath(new URL(`../../${name}`, import.meta.url));
const served = (name: string) => fileURLToPath(new URL(`../public/${name}`, import.meta.url));
const scripts = ['install.sh', 'install.ps1', 'install-slim.sh', 'install-slim.ps1', 'install-admin.sh', 'install-admin.ps1'];

for (const name of scripts) {
  test(`${name}: the served copy is the repository copy`, () => {
    assert.equal(readFileSync(served(name), 'utf8'), readFileSync(repo(name), 'utf8'));
  });
}

for (const installer of [repo('install.sh'), served('install.sh')]) {
  for (const shell of ['sh', 'bash']) {
    test(`${installer} parses in ${shell}`, () => {
      const result = spawnSync(shell, shell === 'bash' ? ['--posix', '-n', installer] : ['-n', installer], { encoding: 'utf8' });
      assert.equal(result.status, 0, result.stderr);
    });
  }
}

test('install.sh installs nothing, downloads nothing and names both installers', () => {
  const root = mkdtempSync(join(tmpdir(), 'ax-retired-installer-'));
  try {
    const home = join(root, 'home');
    const bin = join(root, 'bin');
    mkdirSync(home);
    mkdirSync(bin);
    const trace = join(root, 'network');
    for (const tool of ['curl', 'wget']) writeFileSync(join(bin, tool), `#!/bin/sh\necho "$0 $*" >> "${trace}"\nexit 1\n`, { mode: 0o755 });
    // Piped, as `curl … | sh` runs it, and with arguments the full installer accepted.
    for (const args of [[], ['--uninstall']]) {
      const result = spawnSync('sh', ['-s', '--', ...args], {
        input: readFileSync(served('install.sh'), 'utf8'), encoding: 'utf8',
        env: { HOME: home, PATH: `${bin}:/usr/bin:/bin`, AX_INSTALL_DIR: join(root, 'install'), AX_BIN_DIR: join(root, 'linked') },
      });
      assert.equal(result.status, 1, 'a script that installs nothing does not report success');
      assert.equal(result.stdout, '');
      assert.match(result.stderr, /full ax, with the built-in Command Center, is no longer distributed/);
      assert.match(result.stderr, /nothing was installed or changed/);
      assert.match(result.stderr, /curl -fsSL https:\/\/getax\.wenneker\.io\/install-slim\.sh \| sh/);
      assert.match(result.stderr, /curl -fsSL https:\/\/getax\.wenneker\.io\/install-admin\.sh \| sh/);
    }
    assert.equal(existsSync(trace), false, 'no download was attempted');
    assert.deepEqual(readdirSync(home), [], 'the home directory is untouched');
    assert.deepEqual(readdirSync(root).sort(), ['bin', 'home']);
  } finally { rmSync(root, { recursive: true, force: true }); }
});

test('the retired installers hold no download or install step', () => {
  for (const name of ['install.sh', 'install.ps1']) {
    const text = readFileSync(repo(name), 'utf8');
    assert.doesNotMatch(text, /releases\/|github\.com|tar |Expand-Archive|Invoke-WebRequest|Invoke-RestMethod/, name);
    assert.ok(text.split('\n').length < 40, `${name} is a notice, not an installer`);
  }
  const ps1 = readFileSync(repo('install.ps1'), 'utf8');
  assert.match(ps1, /irm https:\/\/getax\.wenneker\.io\/install-slim\.ps1 \| iex/);
  assert.match(ps1, /irm https:\/\/getax\.wenneker\.io\/install-admin\.ps1 \| iex/);
  assert.match(ps1, /^throw /m);
  // `exit` under `irm | iex` closes the caller's window.
  assert.doesNotMatch(ps1, /^\s*exit\b/m);
});
