import { test } from 'node:test';
import assert from 'node:assert/strict';
import { commandParts, plain, terminalBlocks } from './terminalModel.ts';

const INIT = [
  '┌ ax v2026.12.0',
  '│',
  '◆ Claude Code Created ~/io/ax/.mcp.json',
  '│',
  '◆ Cursor Updated ~/.cursor/mcp.json',
  '│',
  '● Codex not configured — nothing to remove',
  '│',
  '▲ The index is older than the last commit',
  'Indexed 2041 files in 3.2 s',
  '│',
  '◇ Next: index a project ─────────────────────────────╮',
  '│ cd ~/io/ax                                           │',
  '│ ax init  # build a project\'s graph (one time; auto-syncs after)   │',
  '├──────────────────────────────────────────────────────╯',
  '│',
  '└ Done! Restart your agent to use ax.',
  '',
];

test('the clack output of ax init becomes steps, a note and the result', () => {
  const blocks = terminalBlocks(INIT);
  assert.deepEqual(blocks[0], { kind: 'title', text: 'ax v2026.12.0' });
  assert.deepEqual(blocks[1], { kind: 'step', tone: 'ok', text: 'Claude Code Created ~/io/ax/.mcp.json' });
  assert.deepEqual(blocks[2], { kind: 'step', tone: 'changed', text: 'Cursor Updated ~/.cursor/mcp.json' }, 'an update is a change');
  assert.equal(blocks[3]?.kind === 'step' && blocks[3].tone, 'info');
  assert.equal(blocks[4]?.kind === 'step' && blocks[4].tone, 'warn');
  assert.deepEqual(blocks[5], { kind: 'text', text: 'Indexed 2041 files in 3.2 s' });
  assert.deepEqual(blocks[6], { kind: 'note', title: 'Next: index a project', lines: ['cd ~/io/ax', "ax init  # build a project's graph (one time; auto-syncs after)"] });
  assert.deepEqual(blocks[7], { kind: 'done', text: 'Done! Restart your agent to use ax.', ok: true });
  assert.equal(blocks.length, 8, 'bare bars and empty lines are left out');
});

test('colour codes and the ASCII glyphs are read too', () => {
  assert.equal(plain('\u001b[32m◆\u001b[0m ok  '), '◆ ok');
  const blocks = terminalBlocks(['T ax v1', '|', 'o Next ----+', '| cd /p |', '+-----+', 'L Done!']);
  assert.deepEqual(blocks.map((b) => b.kind), ['title', 'note', 'done']);
});

test('a note that never closes still shows', () => {
  const blocks = terminalBlocks(['◇ Next ──╮', '│ ax init │']);
  assert.deepEqual(blocks, [{ kind: 'note', title: 'Next', lines: ['ax init'] }]);
});

test('a note line splits into its command and comment', () => {
  assert.deepEqual(commandParts('ax init  # build the graph'), { command: 'ax init', comment: 'build the graph' });
  assert.deepEqual(commandParts('cd ~/io/ax'), { command: 'cd ~/io/ax', comment: '' });
});

test('the command, log lines and a plain Done are told apart', () => {
  const blocks = terminalBlocks(['$ ax init /p --profile clean', '2026-12-13T18:42:18.125262Z INFO ax_core::policy_dedup: policy dedup: skill x', '2026-12-13T18:42:18Z WARN slow', 'Done.']);
  assert.deepEqual(blocks, [
    { kind: 'command', text: 'ax init /p --profile clean' },
    { kind: 'log', level: 'info', text: 'policy dedup: skill x' },
    { kind: 'log', level: 'warn', text: 'slow' },
    { kind: 'done', text: 'Done.', ok: true },
  ]);
});
