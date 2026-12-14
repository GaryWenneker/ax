import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { ACCENTS, ACCENT_KEY, DEFAULT_ACCENT, PILLAR_ACCENTS, accentFrom, contrast, createAccentStore, type AccentEnv } from './accentModel.ts';
import { NAV_GROUPS } from './pages.ts';

const BG = '#080a09';
const PANEL = '#101411';
const RAISED = '#151a16';

function fakeEnv(initial: Record<string, string> = {}) {
  const items = new Map(Object.entries(initial));
  const attrs: Record<string, string> = {};
  const env: AccentEnv = {
    storage: () => ({ getItem: (key) => items.get(key) ?? null, setItem: (key, value) => { items.set(key, value); } }),
    root: () => ({ setAttribute: (name, value) => { attrs[name] = value; } }),
  };
  return { env, items, attrs };
}

test('the variants are the six of the spec and multi color, lime first and default', () => {
  assert.deepEqual(ACCENTS.map((a) => a.id), ['lime', 'vscode', 'cursor', 'graphite', 'steel', 'sand', 'multi']);
  assert.deepEqual(ACCENTS.map((a) => a.label), ['Lime', 'VS Code blue', 'Cursor frost', 'Graphite', 'Steel', 'Sand', 'Multi color']);
  assert.equal(DEFAULT_ACCENT, 'lime');
  assert.equal(ACCENT_KEY, 'ax-admin:accent');
});

test('A4: accentFrom keeps a known id and turns anything else into lime', () => {
  for (const def of ACCENTS) assert.equal(accentFrom(def.id), def.id);
  for (const bad of ['hotpink', '', 'Sand', ' sand', null, undefined, 7, {}, ['sand']]) assert.equal(accentFrom(bad), 'lime');
});

test('R1: a color that was removed from the picker is lime', () => {
  for (const removed of ['mint', 'cyan', 'violet', 'amber', 'rose']) {
    assert.equal(accentFrom(removed), 'lime');
    const { env, attrs, items } = fakeEnv({ [ACCENT_KEY]: removed });
    assert.equal(createAccentStore(env).get(), 'lime');
    assert.equal(attrs['data-accent'], 'lime');
    assert.equal(items.get(ACCENT_KEY), removed, 'the stored value is left alone until the user picks');
  }
});

test('contrast is the WCAG ratio', () => {
  assert.equal(contrast('#000000', '#ffffff'), 21);
  assert.equal(contrast('#ffffff', '#000000'), 21);
  assert.equal(contrast('#777777', '#777777'), 1);
  assert.ok(Math.abs(contrast('#767676', '#ffffff') - 4.54) < 0.01);
});

test('A9: every variant meets the contrast thresholds', () => {
  assert.equal(ACCENTS.length, 7);
  for (const def of ACCENTS) {
    assert.ok(contrast(def.accent, BG) >= 7, `${def.id} accent on bg`);
    assert.ok(contrast(def.accent, PANEL) >= 7, `${def.id} accent on panel`);
    assert.ok(contrast(def.accent, RAISED) >= 7, `${def.id} accent on raised`);
    assert.ok(contrast(def.dim, PANEL) >= 4.5, `${def.id} dim on panel`);
    assert.ok(contrast(def.ink, def.accent) >= 4.5, `${def.id} ink on accent`);
  }
});

test('A9: the colors in the table are the colors in design.css', () => {
  const css = readFileSync(new URL('./styles/design.css', import.meta.url), 'utf8');
  const token = (block: string, name: string) => new RegExp(`--${name}:\\s*(#[0-9a-f]{6})\\s*;`, 'i').exec(block)?.[1]?.toLowerCase();
  const colors = (block: string | undefined) => block === undefined ? undefined : { accent: token(block, 'accent'), dim: token(block, 'accent-dim'), ink: token(block, 'accent-ink') };
  assert.equal(ACCENTS.length, 7);
  for (const def of ACCENTS) {
    const block = def.id === DEFAULT_ACCENT
      ? /:root\s*\{([^}]*)\}/.exec(css)?.[1]
      : new RegExp(`:root\\[data-accent=['"]${def.id}['"]\\]\\s*\\{([^}]*)\\}`).exec(css)?.[1];
    assert.deepEqual(colors(block), { accent: def.accent, dim: def.dim, ink: def.ink }, def.id);
  }
  // No variant block exists for an id the table does not know.
  const ids = [...css.matchAll(/:root\[data-accent=['"]([a-z]+)['"]\]\s*\{/g)].map((m) => m[1]);
  assert.deepEqual(ids.sort(), ACCENTS.map((a) => a.id).filter((id) => id !== DEFAULT_ACCENT).sort());
});

test('A1: without a stored value the store starts on lime and marks the root', () => {
  const { env, attrs, items } = fakeEnv();
  const store = createAccentStore(env);
  assert.equal(store.get(), 'lime');
  assert.equal(attrs['data-accent'], 'lime');
  assert.equal(items.has(ACCENT_KEY), false);
});

test('A3: a stored variant is used from the start', () => {
  const { env, attrs } = fakeEnv({ [ACCENT_KEY]: 'vscode' });
  const store = createAccentStore(env);
  assert.equal(store.get(), 'vscode');
  assert.equal(attrs['data-accent'], 'vscode');
});

test('A4: an unknown stored value starts on lime', () => {
  const { env, attrs } = fakeEnv({ [ACCENT_KEY]: 'hotpink' });
  assert.equal(createAccentStore(env).get(), 'lime');
  assert.equal(attrs['data-accent'], 'lime');
});

test('A2: set marks the root, stores the id and tells the listeners once', () => {
  const { env, attrs, items } = fakeEnv();
  const store = createAccentStore(env);
  let calls = 0;
  const off = store.subscribe(() => { calls += 1; });
  store.set('vscode');
  assert.equal(store.get(), 'vscode');
  assert.equal(attrs['data-accent'], 'vscode');
  assert.equal(items.get(ACCENT_KEY), 'vscode');
  assert.equal(calls, 1);
  store.set('vscode');
  assert.equal(calls, 1, 'the same accent is not announced again');
  off();
  store.set('sand');
  assert.equal(calls, 1, 'an unsubscribed listener is not called');
  assert.equal(items.get(ACCENT_KEY), 'sand');
});

test('set refuses an id that is not a variant', () => {
  const { env, attrs, items } = fakeEnv({ [ACCENT_KEY]: 'steel' });
  const store = createAccentStore(env);
  store.set('hotpink' as never);
  assert.equal(store.get(), 'steel');
  assert.equal(attrs['data-accent'], 'steel');
  assert.equal(items.get(ACCENT_KEY), 'steel');
});

test('A5: storage that throws gives the default and still lets the color change', () => {
  const attrs: Record<string, string> = {};
  const root = () => ({ setAttribute: (name: string, value: string) => { attrs[name] = value; } });
  const unavailable = createAccentStore({ storage: () => { throw new Error('denied'); }, root });
  assert.equal(unavailable.get(), 'lime');
  unavailable.set('cursor');
  assert.equal(unavailable.get(), 'cursor');
  assert.equal(attrs['data-accent'], 'cursor');

  const full = createAccentStore({
    storage: () => ({ getItem: () => { throw new Error('read'); }, setItem: () => { throw new Error('quota'); } }),
    root,
  });
  assert.equal(full.get(), 'lime');
  let calls = 0;
  full.subscribe(() => { calls += 1; });
  full.set('graphite');
  assert.equal(full.get(), 'graphite');
  assert.equal(attrs['data-accent'], 'graphite');
  assert.equal(calls, 1);
});

test('multi color: every navigation group has a color that meets the thresholds in both themes', () => {
  assert.deepEqual(Object.keys(PILLAR_ACCENTS).sort(), NAV_GROUPS.map((g) => g.id).sort());
  const LIGHT = ['#f4f6f2', '#ffffff', '#f7f9f5'];
  for (const [id, def] of Object.entries(PILLAR_ACCENTS)) {
    for (const ground of [BG, PANEL, RAISED]) assert.ok(contrast(def.dark.accent, ground) >= 7, `${id} dark accent on ${ground}`);
    assert.ok(contrast(def.dark.dim, PANEL) >= 4.5, `${id} dark dim`);
    assert.ok(contrast(def.dark.ink, def.dark.accent) >= 4.5, `${id} dark ink`);
    for (const ground of LIGHT) assert.ok(contrast(def.light.accent, ground) >= 4.5, `${id} light accent on ${ground}`);
    assert.ok(contrast(def.light.dim, '#ffffff') >= 4.5, `${id} light dim`);
    assert.ok(contrast(def.light.ink, def.light.accent) >= 4.5, `${id} light ink`);
  }
  assert.equal(new Set(Object.values(PILLAR_ACCENTS).map((def) => def.dark.accent)).size, NAV_GROUPS.length, 'no two groups share a color');
});

test('multi color: the colors in the table are the colors in design.css', () => {
  const css = readFileSync(new URL('./styles/design.css', import.meta.url), 'utf8');
  for (const [id, def] of Object.entries(PILLAR_ACCENTS)) {
    for (const [theme, colors] of [['', def.dark], ["[data-theme='light']", def.light]] as const) {
      const line = `:root${theme}[data-accent='multi'][data-pillar='${id}'], :root${theme}[data-accent='multi'] [data-pillar='${id}'] { --accent: ${colors.accent}; --accent-dim: ${colors.dim}; --accent-ink: ${colors.ink}; }`;
      assert.ok(css.includes(line), `${id} ${theme || 'dark'}`);
    }
  }
});
