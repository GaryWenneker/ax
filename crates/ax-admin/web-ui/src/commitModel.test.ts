import assert from 'node:assert/strict';
import { test } from 'node:test';
import { commitTreeRows, diffStat, fileDiff, isCommitMemory, parseCommitDetail, parseCommitMemory, splitTrailers, statBlocks } from './commitModel.ts';

const MEMORY = `AX Admin Local models: Activate button and a clear active model per group

Each group lists its active model first
with a green Active badge.

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>

Commit: 5cfaca14774a53128619677020a50eceb3b531e4 (2026-12-12 09:45)
Turn: turn-abc (ax history --id turn-abc)

Changed files (9):
- +7 -2 crates/ax-admin/web-ui/e2e/docs-screenshots.spec.ts
- +34 -14 crates/ax-admin/web-ui/src/pages/settingsSemantic.tsx
- +2 -2 crates/ax-cli/src/commands/model.rs
- binary site/public/screenshots/local-models.png
- and 5 more`;

test('trailers come off the message as people', () => {
  const { body, trailers } = splitTrailers('Body line\n\nCo-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>\nSigned-off-by: Gary');
  assert.equal(body, 'Body line');
  assert.deepEqual(trailers, [
    { key: 'Co-Authored-By', name: 'Claude Opus 5.5', email: 'noreply@anthropic.com' },
    { key: 'Signed-off-by', name: 'Gary', email: null },
  ]);
});

test('an old commit memory reads as a commit', () => {
  assert.ok(isCommitMemory(MEMORY));
  assert.ok(!isCommitMemory('A decision about commits'));
  const c = parseCommitMemory('fallback', MEMORY)!;
  assert.equal(c.hash, '5cfaca14774a53128619677020a50eceb3b531e4');
  assert.equal(c.short, '5cfaca1');
  assert.equal(c.subject, 'AX Admin Local models: Activate button and a clear active model per group');
  assert.equal(c.body, 'Each group lists its active model first\nwith a green Active badge.');
  assert.equal(c.trailers[0]!.name, 'Claude Opus 5.5');
  assert.equal(c.turn, 'turn-abc');
  assert.equal(c.files.length, 4);
  assert.deepEqual(c.files[3], { path: 'site/public/screenshots/local-models.png', oldPath: null, status: null, added: 0, removed: 0, binary: true });
  assert.equal(c.moreFiles, 5);
  assert.deepEqual(diffStat(c.files), { added: 43, removed: 18 });
  assert.ok(c.atMs !== null && new Date(c.atMs).getFullYear() === 2026);
});

test('ax_history id=<hash> reads with status letters', () => {
  const c = parseCommitDetail({ commit: {
    hash: 'abcdef1234', short: 'abcdef1', subject: 'S', body: 'B\n\nCo-Authored-By: X <x@y>', author: 'Gary', atMs: 5,
    changes: [{ path: 'b.rs', oldPath: 'a.rs', status: 'R', added: 1, removed: 0, binary: false }, { path: 'x.png', status: 'A', added: 0, removed: 0, binary: true }],
    diff: 'diff --git a/a.rs b/b.rs\n+x\ndiff --git a/x.png b/x.png\nBinary files differ\n', diffChars: 60, truncated: false, remote: 'git@github.com:a/b.git',
  } })!;
  assert.equal(c.files[0]!.status, 'R');
  assert.equal(c.files[0]!.oldPath, 'a.rs');
  assert.equal(c.trailers.length, 1);
  assert.equal(fileDiff(c.diff!, 'b.rs'), 'diff --git a/a.rs b/b.rs\n+x');
  assert.equal(fileDiff(c.diff!, 'x.png'), 'diff --git a/x.png b/x.png\nBinary files differ');
  assert.equal(fileDiff(c.diff!, 'none'), null);
  assert.equal(parseCommitDetail({ text: 'No turn memory' }), null);
});

test('diffstat bar and file tree', () => {
  assert.deepEqual(statBlocks(10, 0), ['add', 'add', 'add', 'add', 'add']);
  assert.deepEqual(statBlocks(1, 99), ['add', 'del', 'del', 'del', 'del']);
  assert.deepEqual(statBlocks(99, 1), ['add', 'add', 'add', 'add', 'del']);
  assert.deepEqual(statBlocks(0, 0), ['none', 'none', 'none', 'none', 'none']);
  const f = (path: string, added = 1) => ({ path, oldPath: null, status: 'M' as const, added, removed: 0, binary: false });
  const rows = commitTreeRows([f('crates/a/src/x.rs', 2), f('crates/a/src/y.rs'), f('crates/b/z.rs'), f('README.md')]);
  assert.deepEqual(rows.map((r) => (r.kind === 'folder' ? `${'  '.repeat(r.depth)}${r.label}/ ${r.files} +${r.added}` : `${'  '.repeat(r.depth)}${r.name}`)), [
    'crates/ 3 +4',
    '  a/src/ 2 +3',
    '    x.rs',
    '    y.rs',
    '  b/ 1 +1',
    '    z.rs',
    'README.md',
  ]);
  const closed = commitTreeRows([f('crates/a/src/x.rs'), f('crates/b/z.rs')], new Set(['crates']));
  assert.equal(closed.length, 1);
});
