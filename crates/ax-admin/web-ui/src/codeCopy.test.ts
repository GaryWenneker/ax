import assert from 'node:assert/strict';
import { test } from 'node:test';
import { copiedLabel, isShellLanguage } from './codeCopy.ts';

test('shell fence names are recognised, others are not', () => {
  for (const name of ['sh', 'bash', 'Shell', 'zsh', 'console', 'powershell']) assert.equal(isShellLanguage(name), true, name);
  for (const name of ['json', 'yaml', 'ts', '']) assert.equal(isShellLanguage(name), false, name);
});

test('the copy button says Copy, then Copied, or how to copy by hand', () => {
  assert.deepEqual(copiedLabel('idle'), { aria: 'Copy', text: '' });
  assert.deepEqual(copiedLabel('copied'), { aria: 'Copied', text: 'Copied' });
  assert.match(copiedLabel('failed').aria, /Ctrl\+C/);
});
