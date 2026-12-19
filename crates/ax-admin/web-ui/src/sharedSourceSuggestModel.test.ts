import { test } from 'node:test';
import assert from 'node:assert/strict';
import { contentsText, isGitAddress, notRegistered, suggestionsFrom } from './sharedSourceSuggestModel.ts';

test('drives and found folders are read, broken entries dropped', () => {
  const s = suggestionsFrom({
    drives: [{ name: 'Google Drive (a@b.c)', path: '/h/Library/CloudStorage/GoogleDrive-a@b.c' }, { name: 'x' }],
    folders: [{ name: 'ax', path: '/d/Team/ax', drive: 'Google Drive (a@b.c)', rules: 3, skills: 1, agents: 0, git: false }, { path: '/no-name' }],
    partial: true,
    scanned: true,
  });
  assert.equal(s.drives.length, 1);
  assert.deepEqual(s.folders, [{ name: 'ax', path: '/d/Team/ax', drive: 'Google Drive (a@b.c)', rules: 3, skills: 1, agents: 0, git: false }]);
  assert.equal(s.partial, true);
  assert.equal(s.scanned, true);
  assert.deepEqual(suggestionsFrom(null), { drives: [], folders: [], partial: false, scanned: false });
});

test('what a found folder holds is said in words', () => {
  assert.equal(contentsText({ rules: 3, skills: 1, agents: 0 }), '3 rules, 1 skill');
  assert.equal(contentsText({ rules: 0, skills: 0, agents: 2 }), '2 agents');
  assert.equal(contentsText({ rules: 0, skills: 0, agents: 0 }), 'Empty');
});

test('folders that are registered already are not offered', () => {
  const found = suggestionsFrom({ folders: [{ name: 'a', path: '/x/a' }, { name: 'b', path: '/x/b' }] }).folders;
  assert.deepEqual(notRegistered(found, [{ path: '/x/a/' }]).map((f) => f.name), ['b']);
});

test('a git address is told from a folder', () => {
  assert.equal(isGitAddress('git@github.com:team/ax-policy.git'), true);
  assert.equal(isGitAddress('https://github.com/team/ax-policy'), true);
  assert.equal(isGitAddress('/Users/me/Drive/team-policy'), false);
});
