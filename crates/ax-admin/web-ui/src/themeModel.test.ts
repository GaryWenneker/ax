import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { ACCENTS, contrast } from './accentModel.ts';
import {
  DEFAULT_THEME, THEMES, THEME_KEY, createThemeStore, themeFrom,
  type ThemeEnv, type ThemeId,
} from './themeModel.ts';

function fakeEnv(stored: Record<string, string> = {}, broken = false) {
  const items = new Map(Object.entries(stored));
  const attrs: Record<string, string> = {};
  const env: ThemeEnv = {
    storage: () => {
      if (broken) throw new Error('storage is off');
      return { getItem: (key) => items.get(key) ?? null, setItem: (key, value) => { items.set(key, value); } };
    },
    root: () => ({ setAttribute: (name, value) => { attrs[name] = value; } }),
  };
  return { env, attrs, items };
}

test('the themes are dark and light, dark first and default', () => {
  assert.deepEqual(THEMES.map((t) => t.id), ['dark', 'light']);
  assert.deepEqual(THEMES.map((t) => t.label), ['Dark', 'Light']);
  assert.equal(DEFAULT_THEME, 'dark');
  assert.equal(THEME_KEY, 'ax-admin:theme');
});

test('themeFrom keeps a known id and turns anything else into dark', () => {
  assert.equal(themeFrom('dark'), 'dark');
  assert.equal(themeFrom('light'), 'light');
  for (const bad of ['Light', ' light', 'system', '', null, undefined, 1, {}, ['light']]) assert.equal(themeFrom(bad), 'dark');
});

test('without a stored value the store starts dark and marks the root', () => {
  const { env, attrs, items } = fakeEnv();
  const store = createThemeStore(env);
  assert.equal(store.get(), 'dark');
  assert.equal(attrs['data-theme'], 'dark');
  assert.equal(items.size, 0, 'nothing is stored until the user chooses');
});

test('a stored theme is shown at once, and an unknown one is dark and left alone', () => {
  const light = fakeEnv({ [THEME_KEY]: 'light' });
  assert.equal(createThemeStore(light.env).get(), 'light');
  assert.equal(light.attrs['data-theme'], 'light');
  const odd = fakeEnv({ [THEME_KEY]: 'sepia' });
  assert.equal(createThemeStore(odd.env).get(), 'dark');
  assert.equal(odd.attrs['data-theme'], 'dark');
  assert.equal(odd.items.get(THEME_KEY), 'sepia');
});

test('choosing a theme marks the root, stores it and tells the listeners once', () => {
  const { env, attrs, items } = fakeEnv();
  const store = createThemeStore(env);
  let calls = 0;
  const off = store.subscribe(() => { calls += 1; });
  store.set('light');
  assert.equal(store.get(), 'light');
  assert.equal(attrs['data-theme'], 'light');
  assert.equal(items.get(THEME_KEY), 'light');
  assert.equal(calls, 1);
  store.set('light');
  assert.equal(calls, 1, 'the same theme again changes nothing');
  store.set('sepia' as ThemeId);
  assert.equal(store.get(), 'light', 'an unknown theme is ignored');
  assert.equal(calls, 1);
  off();
  store.set('dark');
  assert.equal(calls, 1, 'a removed listener hears nothing');
  assert.equal(items.get(THEME_KEY), 'dark');
});

test('without usable storage the choice still holds for this page view', () => {
  const { env, attrs } = fakeEnv({}, true);
  const store = createThemeStore(env);
  assert.equal(store.get(), 'dark');
  store.set('light');
  assert.equal(store.get(), 'light');
  assert.equal(attrs['data-theme'], 'light');
});

test('D1: in both themes every text color is readable on every surface', () => {
  for (const theme of THEMES) {
    const surfaces = Object.entries(theme.surfaces);
    assert.equal(surfaces.length, 6, theme.id);
    for (const [name, color] of [...Object.entries(theme.text), ...Object.entries(theme.status)]) {
      for (const [surface, ground] of surfaces) {
        assert.ok(contrast(color, ground) >= 4.5, `${theme.id}: ${name} on ${surface} is ${contrast(color, ground).toFixed(2)}`);
      }
    }
    assert.deepEqual(Object.keys(theme.text), ['text-hi', 'text', 'text-dim']);
    assert.deepEqual(Object.keys(theme.status), ['ok', 'warn', 'danger', 'info']);
  }
});

test('D1: in both themes every accent is readable as text and under its ink', () => {
  for (const theme of THEMES) {
    assert.deepEqual(Object.keys(theme.accents), ACCENTS.map((a) => a.id), theme.id);
    for (const [id, colors] of Object.entries(theme.accents)) {
      for (const [surface, ground] of Object.entries(theme.surfaces)) {
        assert.ok(contrast(colors.accent, ground) >= 4.5, `${theme.id}: ${id} accent on ${surface}`);
      }
      assert.ok(contrast(colors.ink, colors.accent) >= 4.5, `${theme.id}: ${id} ink on accent`);
      assert.ok(contrast(colors.dim, theme.surfaces['bg-panel']) >= 4.5, `${theme.id}: ${id} dim on panel`);
    }
  }
});

test('D1: the dark theme is the design the admin already had', () => {
  const dark = THEMES[0];
  assert.deepEqual(dark.surfaces, { bg: '#080a09', 'bg-side': '#0b0e0c', 'bg-panel': '#101411', 'bg-raised': '#151a16', 'bg-input': '#0d110e', 'bg-hover': '#182019' });
  assert.deepEqual(dark.text, { 'text-hi': '#f2f5ef', text: '#cdd4c9', 'text-dim': '#8f9a8b' });
  assert.deepEqual(dark.status, { ok: '#7ee2a8', warn: '#f5c35b', danger: '#ff7a7a', info: '#7cc7ff' });
  for (const def of ACCENTS) assert.deepEqual(dark.accents[def.id], { accent: def.accent, dim: def.dim, ink: def.ink });
});

test('D1: the colors in the table are the colors in design.css', () => {
  const css = readFileSync(new URL('./styles/design.css', import.meta.url), 'utf8');
  const token = (block: string | undefined, name: string) => (block === undefined ? undefined : new RegExp(`--${name}:\\s*(#[0-9a-f]{6})\\s*;`, 'i').exec(block)?.[1]?.toLowerCase());
  const base = (theme: ThemeId) => (theme === 'dark' ? /:root\s*\{([^}]*)\}/ : /:root\[data-theme='light'\]\s*\{([^}]*)\}/).exec(css)?.[1];
  const accentBlock = (theme: ThemeId, id: string) => (id === 'lime'
    ? base(theme)
    : new RegExp(theme === 'dark' ? `:root\\[data-accent='${id}'\\]\\s*\\{([^}]*)\\}` : `:root\\[data-theme='light'\\]\\[data-accent='${id}'\\]\\s*\\{([^}]*)\\}`).exec(css)?.[1]);
  for (const theme of THEMES) {
    for (const [name, color] of [...Object.entries(theme.surfaces), ...Object.entries(theme.text), ...Object.entries(theme.status)]) {
      assert.equal(token(base(theme.id), name), color, `${theme.id} --${name}`);
    }
    for (const [id, colors] of Object.entries(theme.accents)) {
      const block = accentBlock(theme.id, id);
      assert.deepEqual({ accent: token(block, 'accent'), dim: token(block, 'accent-dim'), ink: token(block, 'accent-ink') }, colors, `${theme.id} ${id}`);
    }
  }
  assert.match(base('light') ?? '', /color-scheme:\s*light;/);
  // No light block exists for an accent the table does not know.
  const ids = [...css.matchAll(/:root\[data-theme='light'\]\[data-accent='([a-z]+)'\]\s*\{/g)].map((m) => m[1]);
  assert.deepEqual(ids.sort(), ACCENTS.map((a) => a.id).filter((id) => id !== 'lime').sort());
});
