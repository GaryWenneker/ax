import assert from 'node:assert/strict';
import { test } from 'node:test';
import { parsePlugins, pluginsSummary } from './pluginsModel.ts';

const ANSWER = {
  count: 2,
  trustedCount: 1,
  plugins: [
    { name: 'shader', extensions: ['.glsl', '.wgsl'], mode: 'wasm', trusted: false },
    { name: 'proto', extensions: ['.proto'], mode: 'process', trusted: true },
  ],
};

test('F1: an ax_plugins answer is read, by name', () => {
  assert.deepEqual(parsePlugins(ANSWER), [
    { name: 'proto', extensions: ['.proto'], kind: 'Program', trusted: true },
    { name: 'shader', extensions: ['.glsl', '.wgsl'], kind: 'WebAssembly', trusted: false },
  ]);
  assert.deepEqual(parsePlugins({ plugins: [] }), []);
});

test('F1: anything else is refused, and odd rows are read safely', () => {
  for (const raw of [null, undefined, 'text', [], {}, { plugins: {} }, { count: 2 }]) assert.equal(parsePlugins(raw), null);
  assert.deepEqual(
    parsePlugins({ plugins: [{ name: '' }, 'x', { name: 'a', extensions: '.a', mode: 'other', trusted: 'yes', command: '/opt/x' }, { name: 'b', extensions: ['.b', 7], mode: 'wasm', trusted: 1 }] }),
    // Truthy is not trusted, an unknown kind is said to be unknown, and nothing but the four fields is kept.
    [{ name: 'a', extensions: [], kind: 'Unknown kind', trusted: false }, { name: 'b', extensions: ['.b'], kind: 'WebAssembly', trusted: false }],
  );
});

test('F1: the summary counts what may run', () => {
  assert.equal(pluginsSummary(parsePlugins(ANSWER)!), '2 plugins, 1 trusted to run.');
  assert.equal(pluginsSummary([]), 'This project has no plugins.');
  assert.equal(pluginsSummary([{ name: 'a', extensions: [], kind: 'Program', trusted: true }]), '1 plugin, trusted to run.');
  assert.equal(pluginsSummary([{ name: 'a', extensions: [], kind: 'Program', trusted: false }]), '1 plugin, not trusted to run.');
  assert.equal(pluginsSummary([{ name: 'a', extensions: [], kind: 'Program', trusted: false }, { name: 'b', extensions: [], kind: 'Program', trusted: false }]), '2 plugins, none trusted to run.');
});
