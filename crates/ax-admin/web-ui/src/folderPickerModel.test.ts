import { test } from 'node:test';
import assert from 'node:assert/strict';
import { crumbsOf, filterFolders, folderListingFrom, tilde } from './folderPickerModel.ts';

test('a listing is read, and something else is not', () => {
  const l = folderListingFrom({ path: '/Users/me', parent: '/Users', home: '/Users/me', roots: ['/'], ax: false, git: false, truncated: false, folders: [{ name: 'io', path: '/Users/me/io', ax: true, git: true, hidden: false }, { nope: 1 }] });
  assert.equal(l?.folders.length, 1);
  assert.equal(l?.folders[0]?.ax, true);
  assert.equal(folderListingFrom({ path: '/x' }), null, 'no folders: not a listing');
  assert.equal(folderListingFrom(null), null);
});

test('a path becomes steps to click back to', () => {
  assert.deepEqual(crumbsOf('/Users/me/io'), [
    { label: '/', path: '/' }, { label: 'Users', path: '/Users' }, { label: 'me', path: '/Users/me' }, { label: 'io', path: '/Users/me/io' },
  ]);
  assert.deepEqual(crumbsOf('/'), [{ label: '/', path: '/' }]);
  assert.deepEqual(crumbsOf('/Users/me/io', '/Users/me'), [{ label: '~', path: '/Users/me' }, { label: 'io', path: '/Users/me/io' }], 'inside home: from ~');
  assert.equal(crumbsOf('/opt/x', '/Users/me')[0]?.label, '/');
  assert.deepEqual(crumbsOf('C:\\Users\\me'), [
    { label: 'C:\\', path: 'C:\\' }, { label: 'Users', path: 'C:\\Users' }, { label: 'me', path: 'C:\\Users\\me' },
  ]);
});

test('the home folder shows as ~ and folders filter by name', () => {
  assert.equal(tilde('/Users/me/io/ax', '/Users/me'), '~/io/ax');
  assert.equal(tilde('/Users/me', '/Users/me'), '~');
  assert.equal(tilde('/Users/meadow', '/Users/me'), '/Users/meadow', 'only whole folder names');
  const folders = [{ name: 'ax', path: '/a/ax', ax: true, git: true, hidden: false }, { name: 'Docs', path: '/a/Docs', ax: false, git: false, hidden: false }];
  assert.deepEqual(filterFolders(folders, 'do').map((f) => f.name), ['Docs']);
  assert.equal(filterFolders(folders, ' ').length, 2);
});
