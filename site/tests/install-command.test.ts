import assert from 'node:assert/strict';
import test from 'node:test';
import {
	INSTALL_SLIM,
	INSTALL_SLIM_WINDOWS,
	installCommandFor,
	detectInstallOS,
} from '../src/lib/install-command.ts';

test('macOS visitors get the shell installer', () => {
	assert.equal(
		installCommandFor('MacIntel', 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)'),
		INSTALL_SLIM,
	);
	assert.equal(installCommandFor('macOS', ''), INSTALL_SLIM);
});

test('Linux and other non-Windows visitors get the shell installer', () => {
	assert.equal(installCommandFor('Linux x86_64', ''), INSTALL_SLIM);
	assert.equal(
		installCommandFor('iPhone', 'Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X)'),
		INSTALL_SLIM,
	);
	assert.equal(installCommandFor('', ''), INSTALL_SLIM);
});

test('Windows visitors get the PowerShell installer', () => {
	assert.equal(installCommandFor('Win32', ''), INSTALL_SLIM_WINDOWS);
	assert.equal(installCommandFor('Windows', ''), INSTALL_SLIM_WINDOWS);
	assert.equal(
		installCommandFor('', 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)'),
		INSTALL_SLIM_WINDOWS,
	);
});

test('desktop platform detection distinguishes macOS, Linux, Windows and WSL2', () => {
	assert.equal(detectInstallOS('macOS'), 'macos');
	assert.equal(detectInstallOS('MacIntel'), 'macos');
	assert.equal(detectInstallOS('Linux x86_64'), 'linux');
	assert.equal(detectInstallOS('Windows'), 'windows');
	assert.equal(detectInstallOS('Win32'), 'windows');
	assert.equal(detectInstallOS('Linux', 'Microsoft WSL2'), 'wsl2');
	assert.equal(installCommandFor('Linux', 'Microsoft WSL2'), INSTALL_SLIM);
});

test('mobile and unknown browsers ask for the development computer', () => {
	assert.equal(detectInstallOS('Linux armv8l', 'Android 16'), null);
	assert.equal(detectInstallOS('iPhone', 'iPhone OS 18'), null);
	assert.equal(detectInstallOS('MacIntel', 'Macintosh', 5), null);
	assert.equal(detectInstallOS('', ''), null);
});

import { installerCommand, installerShell } from '../src/scripts/minimal-download.ts';
test('all primary installation paths offer script commands and correct shells', () => {
  for (const os of ['macos', 'linux', 'windows', 'wsl2'] as const) {
    // The primary path is headless ax. No command points at the full ax.
    assert.equal(installerCommand(os), os === 'windows' ? INSTALL_SLIM_WINDOWS : INSTALL_SLIM);
    assert.ok(installerShell(os).length > 0);
    // Headless ax is the only product; `ax admin` brings the interface, so no ax-admin installer is offered.
    assert.doesNotMatch(installerCommand(os, 'slim'), /releases\/|tar\.gz|\.zip/);
    assert.match(installerCommand(os, 'slim'), /install-slim\.(sh|ps1) /);
  }
  assert.equal(installerShell('windows'), 'PowerShell');
  assert.equal(installerShell('wsl2'), 'your WSL2 Linux terminal');
});

test('no install command names the installers of the full ax', async () => {
  const commands = await import('../src/lib/install-command.ts');
  for (const [name, value] of Object.entries(commands)) {
    if (typeof value !== 'string') continue;
    assert.doesNotMatch(value, /\/install\.(sh|ps1)\b/, name);
  }
  assert.equal('INSTALL_UNIX' in commands, false);
  // The separate ax-admin installers stay served for old links but are not offered.
  assert.equal('INSTALL_ADMIN_UNIX' in commands, false);
  assert.equal('INSTALL_ADMIN_WINDOWS' in commands, false);
  assert.equal('INSTALL_WINDOWS' in commands, false);
});
