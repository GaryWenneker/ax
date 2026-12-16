import { test } from 'node:test';
import assert from 'node:assert/strict';
import type { CliBackend } from './answerBackendModel.ts';
import { choiceLabel, choosable, commandLanguage, needsSetup, parseBackends, parseTest, platformLine, stateLine } from './answerBackendModel.ts';

const raw = {
  chosen: 'claude',
  platform: { os: 'macos', family: null, arch: 'aarch64' },
  note: 'ax never uses an API key.',
  localAvailable: true,
  backends: [
    { id: 'claude', label: 'Claude CLI', product: 'Claude Code', installed: true, path: '/u/.local/bin/claude', version: '2.1.278', signedIn: true, account: 'claude.ai',
      install: { docs: 'https://code.claude.com/docs/en/setup', commands: [{ label: 'Native installer', command: 'curl -fsSL https://claude.ai/install.sh | bash', os: ['macos', 'linux'] }], other: [{ label: 'PowerShell', command: 'irm https://claude.ai/install.ps1 | iex', os: ['windows'] }], login: 'claude auth login' } },
    { id: 'copilot', label: 'Copilot CLI', installed: false, signedIn: null, install: { docs: 'https://docs.github.com/x', commands: [], other: [], login: 'copilot login' } },
    { id: 'codex', label: 'Codex CLI', installed: true, version: '0.9.0', signedIn: false, install: {} },
    { id: 'cursor', label: 'Cursor CLI', installed: true, signedIn: null },
    { id: 'gemini', label: 'nope' },
    'junk',
  ],
};

test('backends parse and drop what they do not know', () => {
  const b = parseBackends(raw)!;
  assert.equal(b.chosen, 'claude');
  assert.deepEqual(b.backends.map((x) => x.id), ['claude', 'copilot', 'codex', 'cursor']);
  assert.equal(b.backends[0]!.install.commands[0]!.os.join(), 'macos,linux');
  assert.equal(b.backends[0]!.install.other[0]!.command, 'irm https://claude.ai/install.ps1 | iex');
  assert.equal(b.backends[2]!.install.login, '');
  assert.equal(parseBackends({ chosen: 'gemini', backends: [] })!.chosen, 'local');
  assert.equal(parseBackends({}), null);
  assert.equal(parseBackends('x'), null);
});

test('state, choice and setup follow the detection', () => {
  const [claude, copilot, codex, cursor] = parseBackends(raw)!.backends as [CliBackend, CliBackend, CliBackend, CliBackend];
  assert.equal(stateLine(claude), 'Installed 2.1.278 · signed in (claude.ai)');
  assert.equal(stateLine(copilot), 'Not installed on this machine');
  assert.equal(stateLine(codex), 'Installed 0.9.0 · not signed in');
  assert.equal(stateLine(cursor), 'Installed · sign-in unknown; use Test');
  assert.deepEqual([claude, copilot, codex, cursor].map(choosable), [true, false, false, true]);
  assert.deepEqual([claude, copilot, codex, cursor].map(needsSetup), [false, true, true, false]);
  assert.equal(choiceLabel('local', []), "ax's local model");
  assert.equal(choiceLabel('claude', [claude]), 'Claude CLI');
});

test('the machine and its commands read well', () => {
  assert.equal(platformLine({ os: 'macos', family: null, arch: 'aarch64' }), 'macOS (arm64)');
  assert.equal(platformLine({ os: 'linux', family: 'debian', arch: 'x86_64' }), 'Linux, Debian family (x86_64)');
  assert.equal(platformLine({ os: 'linux', family: 'other', arch: '' }), 'Linux');
  assert.equal(platformLine({ os: 'windows', family: null, arch: 'x86_64' }), 'Windows (x86_64)');
  assert.equal(commandLanguage({ label: '', command: 'winget install GitHub.Copilot', os: ['windows'] }), 'powershell');
  assert.equal(commandLanguage({ label: '', command: 'npm i -g x', os: ['macos', 'linux', 'windows'] }), 'bash');
});

test('a test result parses', () => {
  assert.deepEqual(parseTest({ ok: true, text: 'Claude CLI answered in 2100 ms.', ms: 2100 }), { ok: true, text: 'Claude CLI answered in 2100 ms.', ms: 2100, error: null });
  assert.equal(parseTest({ ok: false, error: 'not signed in', ms: -1 })!.ms, 0);
  assert.equal(parseTest({}), null);
});
