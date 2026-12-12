import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { UI_LOCALE } from './locale.ts';

const SRC = new URL('.', import.meta.url).pathname;

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return sources(path);
    return /\.(ts|tsx)$/.test(name) && !name.endsWith('.test.ts') ? [path] : [];
  });
}

test('the interface writes dates and numbers in English', () => {
  assert.equal(new Date(Date.UTC(2026, 11, 12, 12)).toLocaleDateString(UI_LOCALE, { weekday: 'long', timeZone: 'UTC' }), 'Saturday');
});

test('no date, time or number is formatted in the browser language', () => {
  const browserLocale =
    /\.toLocale(Date|Time)?String\(\s*(\)|undefined|\[\])|Intl\.(DateTimeFormat|NumberFormat|RelativeTimeFormat|ListFormat|PluralRules)\(\s*(\)|undefined|\[\]|,)/;
  const offenders = sources(SRC).filter((file) => browserLocale.test(readFileSync(file, 'utf8')));
  assert.deepEqual(offenders.map((f) => f.slice(SRC.length)), []);
});
