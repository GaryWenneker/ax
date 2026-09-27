import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { memoryRowHeadline } from './memoryHeadline.ts';

describe('memory row headline', () => {
  it('uses the longer first body line when the stored title is a prefix of it', () => {
    const title = 'als je op het azure devops board kijkt, zie je dat ik meer tickets open heb staa';
    const full = `${title}n voor de git message.`;
    assert.equal(memoryRowHeadline({ title, body: `${full}\n\nFiles: a.rs` }), full);
  });

  it('keeps the title when the body starts with something else', () => {
    assert.equal(
      memoryRowHeadline({ title: 'Cache key', body: 'Invalidate when the generation changes.' }),
      'Cache key',
    );
  });

  it('keeps the title when the first line is not longer', () => {
    assert.equal(memoryRowHeadline({ title: 'Cache key', body: 'Cache key\n\nMore.' }), 'Cache key');
  });

  it('skips blank lines before the first line', () => {
    assert.equal(memoryRowHeadline({ title: 'Hel', body: '\n\n  Hello there\n' }), 'Hello there');
  });

  it('returns the title when the body is empty', () => {
    assert.equal(memoryRowHeadline({ title: 'Note', body: '   \n' }), 'Note');
  });
});
