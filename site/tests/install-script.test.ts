import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import test from 'node:test';

// The full ax is no longer distributed. `install.sh` and `install.ps1` stay at their old
// addresses and run the headless installers, which replace a full ax. Those installers
// are tested by scripts/test-install-*.sh.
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
      const result = spawnSync(shell, shell === 'bash' ? ['--posix', '-n', installer] : ['-n', installer], { encoding: 'utf8', timeout: 10_000 });
      assert.equal(result.status, 0, result.stderr);
    });
  }
}

test('install.sh hands over to install-slim.sh with the same arguments', () => {
  const root = mkdtempSync(join(tmpdir(), 'ax-old-installer-'));
  try {
    const home = join(root, 'home');
    mkdirSync(home);
    const record = join(root, 'args');
    const slim = join(root, 'install-slim.sh');
    writeFileSync(slim, `#!/bin/sh\necho "$*" > "${record}"\necho "slim ran" >&2\n`);
    // Piped, as `curl … | sh` runs it.
    const result = spawnSync('sh', ['-s', '--', '--version', 'v2026.1.0', '--bin-dir', join(root, 'bin')], {
      input: readFileSync(served('install.sh'), 'utf8'), encoding: 'utf8', timeout: 10_000,
      env: { HOME: home, PATH: '/usr/bin:/bin', AX_INSTALL_SLIM_URL: `file://${slim}` },
    });
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.stderr, /full ax is no longer distributed; installing the headless ax/);
    assert.match(result.stderr, /slim ran/);
    assert.match(result.stderr, /install-admin\.sh/);
    assert.equal(readFileSync(record, 'utf8').trim(), `--version v2026.1.0 --bin-dir ${join(root, 'bin')}`);
  } finally { rmSync(root, { recursive: true, force: true }); }
});

test('install.sh fails when install-slim.sh cannot be downloaded', () => {
  const root = mkdtempSync(join(tmpdir(), 'ax-old-installer-'));
  try {
    const result = spawnSync('sh', ['-s'], {
      input: readFileSync(served('install.sh'), 'utf8'), encoding: 'utf8', timeout: 10_000,
      env: { HOME: root, PATH: '/usr/bin:/bin', AX_INSTALL_SLIM_URL: `file://${join(root, 'missing.sh')}` },
    });
    assert.notEqual(result.status, 0);
    assert.match(result.stderr, /download failed/);
  } finally { rmSync(root, { recursive: true, force: true }); }
});

test('the old install addresses run the headless installers and nothing else', () => {
  const sh = readFileSync(repo('install.sh'), 'utf8');
  assert.match(sh, /https:\/\/getax\.wenneker\.io\/install-slim\.sh/);
  assert.doesNotMatch(sh, /releases\/|github\.com|tar /);
  const ps1 = readFileSync(repo('install.ps1'), 'utf8');
  assert.match(ps1, /https:\/\/getax\.wenneker\.io\/install-slim\.ps1/);
  assert.match(ps1, /irm https:\/\/getax\.wenneker\.io\/install-admin\.ps1 \| iex/);
  assert.doesNotMatch(ps1, /releases\/|github\.com|Expand-Archive|Invoke-WebRequest/);
  for (const text of [sh, ps1]) assert.ok(text.split('\n').length < 40, 'a hand-over, not an installer');
  // `exit` under `irm | iex` closes the caller's window.
  assert.doesNotMatch(ps1, /^\s*exit\b/m);
});

// PowerShell unrolls a returned array: a user PATH with one entry came back as a string,
// and `string + string` merged the ax folder into that entry without a ';'. Every caller
// wraps the result in @(), and the slim installer also fixes this session's PATH and
// verifies with Get-Command.
for (const name of ['install-slim.ps1', 'install-admin.ps1']) {
  test(`${name}: every read of the user PATH is wrapped in @()`, () => {
    const text = readFileSync(repo(name), 'utf8');
    const calls = text.split('\n').filter((line) => /Get-UserPathEntries/.test(line) && !/^\s*function\s/.test(line) && !/^\s*#/.test(line));
    assert.ok(calls.length >= 2, 'install and uninstall read the user PATH');
    for (const line of calls) assert.match(line, /@\(Get-UserPathEntries\)/, line);
  });
}

test('install-slim.ps1 updates this session, verifies with Get-Command and explains a blocked PATH', () => {
  const text = readFileSync(repo('install-slim.ps1'), 'utf8');
  assert.match(text, /Add-SessionPath \$binDir/);
  assert.match(text, /Get-Command ax -CommandType Application/);
  assert.match(text, /RegistryValueKind\]::ExpandString/);
  assert.match(text, /DoNotExpandEnvironmentNames/);
  assert.match(text, /reg\.exe/);
  assert.match(text, /the user PATH could not be changed/);
  assert.match(text, /AX_BIN/);
});

test('install-slim.ps1 keeps the previous ax and the docs name the way back', () => {
  const text = readFileSync(repo('install-slim.ps1'), 'utf8');
  assert.match(text, /\[switch\]\$Rollback/);
  assert.match(text, /\$env:AX_ROLLBACK -eq '1'/);
  assert.match(text, /\$previous = "\$exe\.previous"/);
  // Leftovers of a running ax are removed by name; the kept program must not match.
  assert.match(text, /-Filter 'ax\.exe\.old-\*'/);
  const command = "$env:AX_ROLLBACK = '1'; irm https://getax.wenneker.io/install-slim.ps1 | iex";
  assert.ok(text.includes(command.replace('$env', '`$env')), 'the installer prints the rollback command');
  for (const page of ['site/src/content/docs/guides/headless-ax.md', 'site/src/content/docs/troubleshooting.md']) {
    assert.ok(readFileSync(repo(page), 'utf8').includes(command), `${page} names the rollback command`);
  }
});
