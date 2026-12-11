import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { expect, test, type Page } from '@playwright/test';

// The Files page with a project of many files: the list comes in one call (the compact
// table of `ax_files`), and a tree with every folder open draws only the rows on screen.
//
// AX_E2E_FILES_BENCH=<count> makes the project that large (default 1500) and prints how
// long the page took, next to the way the page read the list before: the plain list,
// which the server moves to its context cache, read back with ax_expand page by page.
//
//   AX_E2E_FILES_BENCH=11290 AX_E2E_PLAYWRIGHT_ARGS="e2e/files-large.spec.ts" tools/ax-admin-e2e.sh AX AX_ADMIN
test.describe.configure({ mode: 'serial' });

const env = (name: string): string => process.env[name] ?? '';
const ALPHA = env('AX_E2E_ALPHA_URL');
const ALPHA_DIR = env('AX_E2E_ALPHA_DIR');
const ADMIN_KEY = env('AX_E2E_ADMIN_KEY');
const AX = env('AX_E2E_AX_BIN');
const BENCH = Number(env('AX_E2E_FILES_BENCH')) || 0;
const COUNT = BENCH || 1500;
const SHOT = env('AX_E2E_FILES_SHOT');
const NAME = 'Alpha';
const BULK = 'bulk';

const ax = (...args: string[]) => execFileSync(AX, args, { cwd: ALPHA_DIR, stdio: 'pipe' }).toString();

test.beforeAll(() => {
  test.setTimeout(600_000);
  // Deep folders with a few files each, like an export of content items.
  for (let i = 0; i < COUNT; i += 1) {
    const dir = path.join(ALPHA_DIR, BULK, 'items', `Feature ${i % 3}`, 'Components', `Component ${i % 60}`, `Flow ${i % 7}`, `Question ${Math.floor(i / 7) % 40}`);
    fs.mkdirSync(dir, { recursive: true });
    fs.writeFileSync(path.join(dir, `Answer ${i}.yml`), `---\nID: "item-${i}"\nPath: /content/item/${i}\nSharedFields:\n- ID: "field-${i}"\n  Hint: Title\n  Value: "Answer ${i}"\n`);
  }
  // A full index: thousands of new files at once are what it is for.
  ax('index', '.');
});

test.afterAll(() => {
  test.setTimeout(600_000);
  fs.rmSync(path.join(ALPHA_DIR, BULK), { recursive: true, force: true });
  try { ax('sync', '.'); } catch { /* the next story syncs when it needs to */ }
});

test.beforeEach(async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.addInitScript(() => { window.localStorage.setItem('ax-admin:mode', 'hardcore'); });
});

async function connect(page: Page) {
  await page.goto('/');
  const fresh = page.getByTestId('connect-screen');
  await expect(fresh.or(page.getByRole('banner'))).toBeVisible();
  if (await page.getByTestId('active-name').filter({ hasText: new RegExp(`^${NAME}$`) }).count()) return;
  if (!(await fresh.isVisible())) {
    await page.getByRole('button', { name: 'Connections', exact: true }).click();
    await page.getByRole('dialog', { name: 'Connections' }).getByRole('button', { name: 'Add connection' }).click();
  }
  await page.getByLabel('Address').fill(ALPHA);
  await page.getByRole('textbox', { name: 'API key' }).fill(ADMIN_KEY);
  await page.getByLabel(/^Name/).fill(NAME);
  await page.getByRole('button', { name: (await fresh.isVisible()) ? 'Connect' : 'Save and connect', exact: true }).click();
  await expect(page.getByTestId('active-name')).toHaveText(NAME, { timeout: 20_000 });
  const overlay = page.locator('.dialog-overlay');
  await expect(async () => {
    if (await overlay.count()) await page.keyboard.press('Escape');
    await expect(overlay).toHaveCount(0, { timeout: 1_000 });
  }).toPass({ timeout: 10_000 });
}

test('files: a large project is listed in one call and drawn row by row on screen', async ({ page }) => {
  test.setTimeout(300_000);
  await connect(page);
  const calls: string[] = [];
  page.on('request', (request) => {
    const tool = /\/remote\/tools\/([^/?]+)/.exec(request.url())?.[1];
    if (tool === 'ax_files' || tool === 'ax_expand') calls.push(`${tool} ${request.postData() ?? ''}`);
  });

  const started = Date.now();
  await page.goto('/#/code/files');
  const frame = page.locator('.page-frame:not([hidden])');
  const tree = frame.getByRole('tree', { name: 'Files' });
  await expect(tree).toBeVisible({ timeout: 240_000 });
  const pageMs = Date.now() - started;

  // One call for the list, and none to read a cached answer back.
  expect(calls.filter((c) => c.startsWith('ax_expand'))).toEqual([]);
  expect(calls.filter((c) => c.startsWith('ax_files') && c.includes('"table"')).length).toBe(1);
  await expect(tree.getByRole('treeitem', { name: /bulk/ })).toBeVisible();
  await expect(frame.locator('.stat-strip')).toContainText(new RegExp(`${(COUNT + 1).toLocaleString('en-US')}|${COUNT + 1}`));

  // Every folder open: thousands of rows in the tree, a screenful in the page.
  const openStarted = Date.now();
  await frame.getByRole('button', { name: 'Expand all' }).click();
  await expect(tree.getByRole('treeitem', { name: /Answer \d+\.yml/ }).first()).toBeVisible();
  const expandMs = Date.now() - openStarted;
  const drawn = await tree.getByRole('treeitem').count();
  expect(drawn).toBeGreaterThan(5);
  expect(drawn).toBeLessThan(150);

  // The end of the list is reachable: End moves the focus to the last row.
  await tree.getByRole('treeitem').first().focus();
  await page.keyboard.press('End');
  await expect(tree.locator('[role=treeitem]:focus')).toBeVisible();
  await expect(async () => {
    const [top, height, full] = await tree.evaluate((el) => [el.scrollTop, el.clientHeight, el.scrollHeight]);
    expect(top + height).toBeGreaterThan(full - 80);
  }).toPass({ timeout: 5_000 });
  // A file in the middle opens its details.
  await page.keyboard.press('Home');
  const file = tree.getByRole('treeitem', { name: /Answer \d+\.yml/ }).first();
  await file.click();
  await expect(frame.locator('.env-file-detail .detail-title')).toContainText(/Answer \d+\.yml/);
  if (SHOT) {
    await page.waitForLoadState('networkidle').catch(() => undefined);
    await page.screenshot({ path: SHOT });
  }

  if (BENCH) {
    // The way the page read the list before this change, through the same ax-admin.
    const before = await page.evaluate(async () => {
      const list = (await (await fetch('/api/connections')).json()) as { csrf: string; activeId: string };
      const connection = list.activeId;
      const call = async (tool: string, args: unknown) => (await fetch(`/api/remote/tools/${tool}`, {
        method: 'POST', headers: { 'content-type': 'application/json', 'x-ax-admin-csrf': list.csrf }, body: JSON.stringify({ connection, arguments: args }),
      })).json() as Promise<{ text: string; structuredContent: { contextCacheId?: string; nextOffset?: number; chars?: number } | null }>;
      const t0 = performance.now();
      const first = await call('ax_files', {});
      const id = first.structuredContent?.contextCacheId;
      let requests = 1;
      let body = id ? '' : first.text;
      let offset: number | null = id ? 0 : null;
      while (offset !== null) {
        const part = await call('ax_expand', { id, offset, limit: 12_000 });
        requests += 1;
        body += Array.from(part.text).slice(0, part.structuredContent?.chars ?? 0).join('');
        const next = part.structuredContent?.nextOffset;
        offset = typeof next === 'number' && next > offset ? next : null;
      }
      return { ms: Math.round(performance.now() - t0), requests, chars: body.length };
    });
    console.log(`files bench: ${COUNT} files | page with the table: ${pageMs} ms, 1 request | expand all: ${expandMs} ms, ${drawn} rows drawn | plain list read back: ${before.ms} ms, ${before.requests} requests, ${before.chars} characters`);
  }
});
