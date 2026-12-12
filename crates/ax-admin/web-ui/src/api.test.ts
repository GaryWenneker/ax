import assert from 'node:assert/strict';
import { test } from 'node:test';
import { expandedPart, isReuseHit, jsonObjectIn, stubId, withJsonText } from './api.ts';

test('a JSON text answer becomes the structured content', () => {
  const r = withJsonText({ text: '{"files":[{"path":"a.rs"}]}', structuredContent: null, isError: false });
  assert.deepEqual(r.structuredContent, { files: [{ path: 'a.rs' }] });
});

test('other answers stay as they are', () => {
  const kept = { a: 1 };
  assert.equal(withJsonText({ text: '{"b":2}', structuredContent: kept, isError: false }).structuredContent, kept);
  assert.equal(withJsonText({ text: '# Markdown', structuredContent: null, isError: false }).structuredContent, null);
  assert.equal(withJsonText({ text: '{not json', structuredContent: null, isError: false }).structuredContent, null);
  assert.equal(withJsonText({ text: '[1,2]', structuredContent: null, isError: false }).structuredContent, null);
  assert.equal(withJsonText({ text: '{"error":"x"}', structuredContent: null, isError: true }).structuredContent, null);
});

test('only a well-formed cache id is a stub', () => {
  assert.equal(stubId({ text: '', structuredContent: { contextCacheId: 'cc_0123abcd' }, isError: false }), 'cc_0123abcd');
  assert.equal(stubId({ text: '', structuredContent: { contextCacheId: '../x' }, isError: false }), null);
});

test('an expand page gives only the cached reply, without the footers', () => {
  const footer = '\n\n[ax context cache] more remains; ax_expand id offset=12\n\n[ax] 🪓 token budget: this response is ~4k tokens; use a more specific query.';
  assert.equal(expandedPart({ text: `{"a":"é1"}${footer}`, structuredContent: { nextOffset: 10, chars: 10 }, isError: false }), '{"a":"é1"}');
  // An older server says nothing about the length: cut at its footers.
  assert.equal(expandedPart({ text: `{"files":[1,${footer}`, structuredContent: { nextOffset: 12 }, isError: false }), '{"files":[1,');
  assert.equal(expandedPart({ text: '2]}\n\n[ax] 🪓 token budget: this response is ~4k tokens.', structuredContent: { nextOffset: null }, isError: false }), '2]}');
  assert.equal(expandedPart({ text: 'last part', structuredContent: { chars: 9 }, isError: false }), 'last part');
});

test('the JSON object is found behind a staleness warning and before a footer', () => {
  const warning = '⚠️ Some files referenced below were edited since the last index sync —\n- a.rs (edited 20ms ago)\nThe rest of this response is fresh.\n\n';
  assert.deepEqual(jsonObjectIn(`${warning}{"files":[{"path":"a.rs"}]}\n\n[ax] note`), { files: [{ path: 'a.rs' }] });
  assert.deepEqual(jsonObjectIn('{"a":1}'), { a: 1 });
  assert.equal(jsonObjectIn('# Report\n\nNo JSON here.'), null);
  assert.equal(jsonObjectIn('text then {broken'), null);
});

test('a reuse-cache note is recognised, so the page asks again with fresh: true', () => {
  const hit = '[ax cache hit] tool=ax_search id=cc_8a8a2c0a6475fdd1 turn=0 original_tokens=730\nSame call already answered in this conversation.';
  assert.equal(isReuseHit({ text: hit, structuredContent: null, isError: false }), true);
  assert.equal(isReuseHit({ text: '{"results":[]}', structuredContent: { results: [] }, isError: false }), false);
  assert.equal(isReuseHit({ text: hit, structuredContent: null, isError: true }), false);
});
