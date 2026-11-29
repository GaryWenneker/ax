import assert from 'node:assert/strict';
import { test } from 'node:test';
import { parsePlugins, pluginsSummary, trustAsk, untrustAsk } from './pluginsModel.ts';

const ANSWER = {
  count: 2,
  trustedCount: 1,
  plugins: [
    { name: 'shader', extensions: ['.glsl', '.wgsl'], mode: 'wasm', runs: 'build/shader.wasm', trusted: false },
    { name: 'proto', extensions: ['.proto'], mode: 'process', runs: '/opt/tools/extract --fast', trusted: true },
  ],
};

test('F1: an ax_plugins answer is read, by name', () => {
  assert.deepEqual(parsePlugins(ANSWER), [
    { name: 'proto', extensions: ['.proto'], kind: 'Program', runs: '/opt/tools/extract --fast', trusted: true },
    { name: 'shader', extensions: ['.glsl', '.wgsl'], kind: 'WebAssembly', runs: 'build/shader.wasm', trusted: false },
  ]);
  assert.deepEqual(parsePlugins({ plugins: [] }), []);
});

test('F1: anything else is refused, and odd rows are read safely', () => {
  for (const raw of [null, undefined, 'text', [], {}, { plugins: {} }, { count: 2 }]) assert.equal(parsePlugins(raw), null);
  assert.deepEqual(
    parsePlugins({ plugins: [{ name: '' }, 'x', { name: 'a', extensions: '.a', mode: 'other', trusted: 'yes', runs: 7 }, { name: 'b', extensions: ['.b', 7], mode: 'wasm', trusted: 1 }] }),
    // Truthy is not trusted, and an unknown kind is said to be unknown.
    [{ name: 'a', extensions: [], kind: 'Unknown kind', runs: '', trusted: false }, { name: 'b', extensions: ['.b'], kind: 'WebAssembly', runs: '', trusted: false }],
  );
});

test('F1: the summary counts what may run', () => {
  assert.equal(pluginsSummary(parsePlugins(ANSWER)!), '2 plugins, 1 trusted to run.');
  assert.equal(pluginsSummary([]), 'This project has no plugins.');
  const row = (name: string, trusted: boolean) => ({ name, extensions: [], kind: 'Program', runs: 'x', trusted });
  assert.equal(pluginsSummary([row('a', true)]), '1 plugin, trusted to run.');
  assert.equal(pluginsSummary([row('a', false)]), '1 plugin, not trusted to run.');
  assert.equal(pluginsSummary([row('a', false), row('b', false)]), '2 plugins, none trusted to run.');
});

test('L1: the question before trusting says what will run, and where', () => {
  const [proto, shader] = parsePlugins(ANSWER)!;
  assert.deepEqual(trustAsk('Alpha admin', proto!), {
    title: 'Let proto run on Alpha admin?',
    message: 'The server will start this program with its own rights for every matching file: /opt/tools/extract --fast',
    confirm: 'Trust',
  });
  assert.equal(trustAsk('Alpha admin', shader!).message, 'The server will run this WebAssembly module for every matching file: build/shader.wasm');
  // A plugin that names nothing to run says so instead of showing an empty line.
  assert.equal(trustAsk('Alpha admin', { ...proto!, runs: '' }).message, 'The server will start this program with its own rights for every matching file: (its manifest names no command)');
  assert.deepEqual(untrustAsk('Alpha admin', proto!), {
    title: 'Stop trusting proto?',
    message: 'It no longer runs on Alpha admin. Files it handled are not read by it at the next index run.',
    confirm: 'Stop trusting',
  });
});

