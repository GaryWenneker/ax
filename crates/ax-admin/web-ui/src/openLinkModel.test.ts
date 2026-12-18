import { test } from 'node:test';
import assert from 'node:assert/strict';
import { ideOpenLink, openLinkFrom, safeOpenLink } from './openLinkModel.ts';

test('F-038: a Copilot Agents chat opens in VS Code from the folder it ran in', () => {
  assert.deepEqual(ideOpenLink('copilot', '/Users/me/.copilot/chats/99cef30c-5343-41db-8da1-b7ab29824075'), {
    url: 'vscode://agents/agent-host-session/ahp-session/99cef30c-5343-41db-8da1-b7ab29824075',
    ide: 'VS Code',
  });
  assert.equal(ideOpenLink(null, 'C:\\Users\\me\\.copilot\\chats\\abc-1\\sub')?.url, 'vscode://agents/agent-host-session/ahp-session/abc-1');
});

test('F-038: unknown vendors and folders get a badge without a link', () => {
  assert.equal(ideOpenLink('claude', '/Users/me/.copilot/chats/abc'), null);
  assert.equal(ideOpenLink('copilot', '/Users/me/dev/project'), null);
  assert.equal(ideOpenLink('cursor', null), null);
  assert.equal(ideOpenLink('copilot', '/h/.copilot/chats/a?b'), null);
});

test('F-038: only IDE schemes are ever a link', () => {
  assert.equal(safeOpenLink('vscode://agents/agent-host-session/ahp-session/x'), 'vscode://agents/agent-host-session/ahp-session/x');
  assert.equal(safeOpenLink('vscode-insiders://agents/x'), 'vscode-insiders://agents/x');
  assert.equal(safeOpenLink('javascript://alert(1)'), null);
  assert.equal(safeOpenLink('https://example.com'), null);
  assert.equal(safeOpenLink('vscode://a b'), null);
  assert.equal(safeOpenLink(42), null);
  assert.deepEqual(openLinkFrom({ openLink: 'vscode://x/y', openIde: 'VS Code' }), { url: 'vscode://x/y', ide: 'VS Code' });
  assert.equal(openLinkFrom({ openLink: 'file:///etc/passwd' }), null);
});
