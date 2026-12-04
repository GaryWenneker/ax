import assert from 'node:assert/strict';
import { test } from 'node:test';
import { shellTokens } from './shellTokens.ts';
import { quickStart, setupSteps } from './localSetup.ts';

const joined = (command: string) => shellTokens(command).map((t) => t.text).join('');
const ofKind = (command: string, kind: string) => shellTokens(command).filter((t) => t.kind === kind).map((t) => t.text);

test('the program name, its flags and the rest are told apart', () => {
  const command = 'ax mcp remote serve --config ~/.ax/remote-mcp.json --port 7081';
  assert.deepEqual(ofKind(command, 'command'), ['ax']);
  assert.deepEqual(ofKind(command, 'flag'), ['--config', '--port']);
  assert.ok(ofKind(command, 'text').join('').includes('mcp remote serve'));
});

test('each command after an operator gets its own program name', () => {
  assert.deepEqual(ofKind('ax init . && ax index . | head -n 5; echo done', 'command'), ['ax', 'ax', 'head', 'echo']);
});

test('quoted text is one part, also with a flag or an operator inside it', () => {
  const command = `echo "a --b && c" 'd | e'`;
  assert.deepEqual(ofKind(command, 'string'), ['"a --b && c"', `'d | e'`]);
  assert.deepEqual(ofKind(command, 'flag'), []);
  assert.deepEqual(ofKind(command, 'command'), ['echo']);
});

test('a variable set before a command is not taken for the program', () => {
  assert.deepEqual(ofKind('PORT=7081 ax-admin --no-open', 'command'), ['ax-admin']);
});

test('the parts joined together are the command again', () => {
  const commands = [
    '',
    '   ',
    'echo "unclosed',
    'a & b',
    ...quickStart(58784).map((c) => c.value),
    ...setupSteps().flatMap((s) => s.code.map((c) => c.value)),
  ];
  for (const command of commands) assert.equal(joined(command), command);
});
