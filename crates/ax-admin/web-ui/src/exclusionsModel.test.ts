import assert from 'node:assert/strict';
import { test } from 'node:test';
import { configuredBySource, exclusionCount, exclusionsFrom, ignoreKindLabel, shortIgnorePath } from './exclusionsModel.ts';

const ANSWER = {
  builtin: ['node_modules', 'target', '.git', 'target', 7],
  dotDirsIndexed: ['.scripts'],
  configured: [
    { pattern: '**/fixtures/**', source: '~/.ax/config.json', key: 'index.exclude' },
    { pattern: 'docs/generated/', source: 'ax.json', key: 'exclude' },
    { pattern: 'docs/generated/', source: 'ax.json', key: 'exclude' },
    { pattern: '  ', source: 'ax.json' },
    'legacy/',
  ],
  gitignore: {
    enabled: true,
    gitRoot: '/srv/project/',
    files: [
      { path: '/srv/project/.gitignore', kind: 'gitignore', patterns: ['out/', '*.log', 'out/'], truncated: false },
      { path: '/srv/project/.git/info/exclude', kind: 'git-exclude', patterns: [] },
      { kind: 'ignore', patterns: ['x'] },
    ],
  },
  note: 'Add patterns to "exclude" in ax.json.',
};

test('the exclusions answer is read, cleaned and de-duplicated', () => {
  const e = exclusionsFrom(ANSWER);
  assert.ok(e);
  assert.deepEqual(e.builtin, ['node_modules', 'target', '.git']);
  assert.deepEqual(e.dotDirsIndexed, ['.scripts']);
  assert.deepEqual(e.configured.map((c) => `${c.source}:${c.key}:${c.pattern}`), [
    '~/.ax/config.json:index.exclude:**/fixtures/**',
    'ax.json:exclude:docs/generated/',
    'ax.json:exclude:legacy/',
  ]);
  assert.equal(e.gitignore.enabled, true);
  assert.equal(e.gitignore.files.length, 2);
  assert.deepEqual(e.gitignore.files[0]!.patterns, ['out/', '*.log']);
  assert.equal(e.gitignore.files[1]!.truncated, false);
  assert.equal(e.note, 'Add patterns to "exclude" in ax.json.');
  assert.equal(exclusionCount(e), 3 + 3 + 2);
});

test('an answer without exclusions reads as null; partial answers read as empty', () => {
  assert.equal(exclusionsFrom(null), null);
  assert.equal(exclusionsFrom({ files: [] }), null);
  const e = exclusionsFrom({ builtin: 'nope', gitignore: null });
  assert.ok(e);
  assert.deepEqual(e.builtin, []);
  assert.deepEqual(e.configured, []);
  assert.equal(e.gitignore.enabled, false);
  assert.equal(exclusionCount(e), 0);
});

test('configured patterns group by the file that sets them', () => {
  const e = exclusionsFrom(ANSWER);
  assert.ok(e);
  assert.deepEqual(configuredBySource(e.configured), [
    { source: '~/.ax/config.json', key: 'index.exclude', patterns: ['**/fixtures/**'] },
    { source: 'ax.json', key: 'exclude', patterns: ['docs/generated/', 'legacy/'] },
  ]);
});

test('ignore files get a readable kind and a path relative to the git root', () => {
  assert.equal(ignoreKindLabel('git-exclude'), '.git/info/exclude');
  assert.equal(ignoreKindLabel('git-global'), 'global git ignore');
  assert.equal(ignoreKindLabel('other'), 'other');
  assert.equal(shortIgnorePath('/srv/project/web/.gitignore', '/srv/project/'), 'web/.gitignore');
  assert.equal(shortIgnorePath('C:\\repo\\.gitignore', 'C:\\repo'), '.gitignore');
  assert.equal(shortIgnorePath('/home/me/.config/git/ignore', '/srv/project'), '/home/me/.config/git/ignore');
});
