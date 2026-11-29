import assert from 'node:assert/strict';
import { test } from 'node:test';
import { CLIENTS, entryFor, projectAddress, serverName } from './connectModel.ts';

const URL_ = 'https://ax.example.com/projects/my-project/mcp';

test('the clients are the four of the remote MCP guide', () => {
  assert.deepEqual(CLIENTS.map((c) => c.id), ['cursor', 'vscode', 'claude-code', 'proxy']);
  assert.deepEqual(CLIENTS.map((c) => c.file), ['.cursor/mcp.json', '.vscode/mcp.json', '.mcp.json', 'the MCP settings of the client']);
});

test('D3: each entry has the documented shape and names the project address', () => {
  assert.deepEqual(JSON.parse(entryFor('cursor', URL_)), { mcpServers: { 'ax-my-project': { url: URL_ } } });
  assert.deepEqual(JSON.parse(entryFor('vscode', URL_)), { servers: { 'ax-my-project': { type: 'http', url: URL_ } } });
  assert.deepEqual(JSON.parse(entryFor('claude-code', URL_)), { mcpServers: { 'ax-my-project': { type: 'http', url: URL_ } } });
  assert.deepEqual(JSON.parse(entryFor('proxy', URL_)), { mcpServers: { 'ax-my-project': { command: 'ax', args: ['mcp', 'remote', 'proxy', '--url', URL_] } } });
});

test('D3: no entry holds a credential', () => {
  for (const client of CLIENTS) {
    const entry = entryFor(client.id, URL_);
    assert.doesNotMatch(entry, /authorization|bearer|token|api[_-]?key|secret|password|header/i, client.id);
    assert.ok(entry.endsWith('\n'), 'ends with a newline, ready to paste into a file');
  }
});

test('the server name comes from the project id and is safe as a JSON key', () => {
  assert.equal(serverName(URL_), 'ax-my-project');
  assert.equal(serverName('http://127.0.0.1:7081/projects/ax/mcp'), 'ax-ax');
  assert.equal(serverName('https://ax.example.com/projects/My%20Project/mcp'), 'ax-my-project');
  for (const odd of ['https://ax.example.com/mcp', 'not a url', '', 'https://ax.example.com/projects//mcp']) assert.equal(serverName(odd), 'ax-remote', odd);
});

test('the address is what the server reports, else the address of the connection', () => {
  assert.equal(projectAddress({ project_url: URL_ }, 'http://127.0.0.1:7081/projects/ax/mcp'), URL_);
  for (const none of [null, undefined, {}, { project_url: '' }, { project_url: 7 }, 'text']) {
    assert.equal(projectAddress(none, 'http://127.0.0.1:7081/projects/ax/mcp'), 'http://127.0.0.1:7081/projects/ax/mcp');
  }
  // Only an http(s) address is taken from the server.
  assert.equal(projectAddress({ project_url: 'javascript:alert(1)' }, 'http://x/projects/a/mcp'), 'http://x/projects/a/mcp');
});
