import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { loadedPolicyDoc, policyDocDirty, policyDocSnapshot } from './policyDoc.ts';

type Fm = { id: string; tags?: string[]; globs?: string[] };

const normalize = (fm: Fm) => ({ ...fm, tags: fm.tags ?? [], globs: fm.globs ?? [] });
const listsOf = (fm: ReturnType<typeof normalize>) => [fm.globs, fm.tags];

describe('policy doc editor state', () => {
  it('a loaded doc is normalized, its lists split out, and it is not dirty', () => {
    const state = loadedPolicyDoc({ frontmatter: { id: 'a', tags: ['x'] }, body: 'B' }, normalize, listsOf);
    assert.deepEqual(state.fm, { id: 'a', tags: ['x'], globs: [] });
    assert.equal(state.body, 'B');
    assert.deepEqual(state.lists, [[], ['x']]);
    assert.equal(policyDocDirty(state.snapshot, policyDocSnapshot(state.fm, state.body, state.lists)), false);
  });

  it('a body, frontmatter or list edit makes it dirty', () => {
    const state = loadedPolicyDoc({ frontmatter: { id: 'a' }, body: 'B' }, normalize, listsOf);
    assert.equal(policyDocDirty(state.snapshot, policyDocSnapshot(state.fm, 'B2', state.lists)), true);
    assert.equal(policyDocDirty(state.snapshot, policyDocSnapshot({ ...state.fm, id: 'b' }, 'B', state.lists)), true);
    assert.equal(policyDocDirty(state.snapshot, policyDocSnapshot(state.fm, 'B', [['**/*.ts'], []])), true);
  });

  it('is not dirty before the doc has loaded', () => {
    assert.equal(policyDocDirty(null, policyDocSnapshot({ id: 'a' }, '', [])), false);
    assert.equal(policyDocDirty('x', null), false);
  });
});
