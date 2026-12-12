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

test('placeholders, variables, comments and operators get their own colour', async () => {
  const { shellHtml } = await import('./shellTokens.ts');
  const command = 'az repos pr work-item add --id <pr-id> --work-items <id> --org "https://dev.azure.com/x" # link it';
  assert.deepEqual(ofKind(command, 'command'), ['az']);
  assert.deepEqual(ofKind(command, 'flag'), ['--id', '--work-items', '--org']);
  assert.deepEqual(ofKind(command, 'placeholder'), ['<pr-id>', '<id>']);
  assert.deepEqual(ofKind(command, 'string'), ['"https://dev.azure.com/x"']);
  assert.deepEqual(ofKind(command, 'comment'), ['# link it']);
  assert.deepEqual(ofKind('echo $HOME ${X} && FOO=1 ls', 'variable'), ['$HOME', '${X}', 'FOO=1']);
  assert.deepEqual(ofKind('echo $HOME ${X} && FOO=1 ls', 'command'), ['echo', 'ls']);
  assert.equal(joined(command), command);
  assert.equal(shellHtml('a <id> "x<y"'), '<span class="sh-command">a</span> <span class="sh-placeholder">&lt;id&gt;</span> <span class="sh-string">"x&lt;y"</span>');
});

test('each line is a command, unless the line above ends in a backslash', () => {
  assert.deepEqual(ofKind('git status\nnpm test', 'command'), ['git', 'npm']);
  assert.deepEqual(ofKind('ax model pull x \\\n  --from <folder>', 'command'), ['ax']);
  assert.deepEqual(ofKind('$ ax init .', 'command'), ['ax']);
});

test('shell commands are recognised in a block without a language', async () => {
  const { looksLikeShell } = await import('./shellTokens.ts');
  assert.equal(looksLikeShell('az boards work-item relation add --id <id>'), true);
  assert.equal(looksLikeShell('# set up\ngit clone x\ncd x && npm i'), true);
  assert.equal(looksLikeShell('$ whatever --flag'), true);
  assert.equal(looksLikeShell('preflight --prompt History answer grounding and rich links'), true);
  assert.equal(looksLikeShell('This is a sentence.'), false);
  assert.equal(looksLikeShell('use the --force option wisely\nsecond line'), false);
  assert.equal(looksLikeShell('{"a": 1}'), false);
  assert.equal(looksLikeShell('git is a tool\nthat people use'), false);
});
