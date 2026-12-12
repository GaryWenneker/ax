import assert from 'node:assert/strict';
import { test } from 'node:test';
import { DEFAULT_RECENT, emojiName, moveInGrid, pushRecent, readRecent, RECENT_KEY, RECENT_MAX, searchEmoji, type KeyValueStore } from './emojiModel.ts';
import { EMOJI_CATEGORIES } from './emojiData.ts';

const memStore = (): KeyValueStore & { map: Map<string, string> } => {
  const map = new Map<string, string>();
  return { map, getItem: (k) => map.get(k) ?? null, setItem: (k, v) => { map.set(k, v); }, removeItem: (k) => { map.delete(k); } };
};

test('the built-in set is compact, named and has no duplicates', () => {
  const all = EMOJI_CATEGORIES.flatMap((c) => c.emoji);
  assert.ok(all.length >= 400 && all.length <= 900, String(all.length));
  assert.ok(all.every((e) => e.e && e.n));
  assert.equal(new Set(all.map((e) => e.e)).size, all.length);
});

test('search finds by name and by search word, best match first', () => {
  assert.equal(searchEmoji(EMOJI_CATEGORIES, 'thumbs')[0]?.e, '👍');
  assert.equal(searchEmoji(EMOJI_CATEGORIES, '+1')[0]?.e, '👍');
  assert.equal(searchEmoji(EMOJI_CATEGORIES, 'tada')[0]?.e, '🎉');
  assert.ok(searchEmoji(EMOJI_CATEGORIES, 'party').some((e) => e.e === '🎉'));
  assert.ok(searchEmoji(EMOJI_CATEGORIES, 'rocket').some((e) => e.e === '🚀'));
  assert.ok(searchEmoji(EMOJI_CATEGORIES, 'red heart').length >= 1);
  assert.deepEqual(searchEmoji(EMOJI_CATEGORIES, ''), []);
  assert.deepEqual(searchEmoji(EMOJI_CATEGORIES, 'zzqqxx'), []);
  assert.equal(searchEmoji(EMOJI_CATEGORIES, 'face', 5).length, 5);
  assert.equal(emojiName(EMOJI_CATEGORIES, '🚀'), 'rocket');
  assert.equal(emojiName(EMOJI_CATEGORIES, '?'), '?');
});

test('recent emoji: default row, newest first, no duplicates, capped', () => {
  const store = memStore();
  assert.deepEqual(readRecent(store), [...DEFAULT_RECENT]);
  assert.deepEqual(pushRecent(store, '🚀').slice(0, 2), ['🚀', '👍']);
  assert.deepEqual(pushRecent(store, '👍').slice(0, 2), ['👍', '🚀']);
  for (const e of '😀😃😄😁😆😅😂🤣😊😇🙂🙃😉😌😍🥰'.match(/\p{Extended_Pictographic}/gu) ?? []) pushRecent(store, e);
  assert.equal(readRecent(store).length, RECENT_MAX);
  store.setItem(RECENT_KEY, 'not json');
  assert.deepEqual(readRecent(store), [...DEFAULT_RECENT]);
  assert.deepEqual(readRecent(null), [...DEFAULT_RECENT]);
});

test('arrow keys move through the grid and stop at its edges', () => {
  assert.equal(moveInGrid(0, 'ArrowRight', 20, 8), 1);
  assert.equal(moveInGrid(0, 'ArrowLeft', 20, 8), 0);
  assert.equal(moveInGrid(3, 'ArrowDown', 20, 8), 11);
  assert.equal(moveInGrid(15, 'ArrowDown', 20, 8), 19);
  assert.equal(moveInGrid(3, 'ArrowUp', 20, 8), 3);
  assert.equal(moveInGrid(11, 'ArrowUp', 20, 8), 3);
  assert.equal(moveInGrid(5, 'End', 20, 8), 19);
  assert.equal(moveInGrid(5, 'Home', 20, 8), 0);
  assert.equal(moveInGrid(0, 'ArrowDown', 0, 8), -1);
});
