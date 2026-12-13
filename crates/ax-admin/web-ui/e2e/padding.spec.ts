import { expect, test, type Page } from '@playwright/test';
import { PAGES } from '../src/pages';
import { paddingViolations, type PaddingViolation } from '../src/paddingGuard';

// Padding guard (Gary, 2026-12-13): on no page does content run against the edge of a card, a
// table in a card, a blade or a dialog. Every page of AX Admin is opened, at the default width and
// at a narrow one, and src/paddingGuard.ts measures every text, control and chip in every card and
// dialog: each must keep at least 8 px from the panel's left and right edge.
//
//   AX_E2E_PLAYWRIGHT_ARGS="e2e/padding.spec.ts" tools/ax-admin-e2e.sh AX AX_ADMIN
//
// The negative control first proves the guard can fail.

const env = (name: string): string => process.env[name] ?? '';
const ALPHA = env('AX_E2E_ALPHA_URL');
const ADMIN_KEY = env('AX_E2E_ADMIN_KEY');
const NAME = 'Alpha padding';
const MIN = 8;

test.describe.configure({ mode: 'serial' });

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
  const overlay = page.locator('.dialog-overlay:not([hidden])');
  await expect(async () => {
    if (await overlay.count()) await page.keyboard.press('Escape');
    await expect(overlay).toHaveCount(0, { timeout: 1_000 });
  }).toPass({ timeout: 10_000 });
}

const measure = (page: Page): Promise<PaddingViolation[]> => page.evaluate(paddingViolations, MIN);
const lines = (found: PaddingViolation[]) => found.map((v) => `${v.panel}: ${v.what} — ${v.side} ${v.gap}px`).join('\n');

test('the guard fails on content against a card edge (negative control)', async ({ page }) => {
  await page.setContent(`<section class="card" style="width:300px;padding:0;overflow:hidden">
    <p style="margin:0;padding:0 16px">padded text</p>
    <p id="bad" style="margin:0;white-space:nowrap">text that runs to the edge and past it, unpadded</p>
  </section>`);
  const found = await measure(page);
  expect(found.some((v) => v.what.includes('runs to the edge') && v.side === 'left')).toBe(true);
  expect(found.some((v) => v.what.includes('runs to the edge') && v.side === 'right')).toBe(true);
  expect(found.some((v) => v.what.includes('padded text'))).toBe(false);
  // With the padding the guard asks for, it passes.
  await page.locator('#bad').evaluate((el) => { (el as HTMLElement).style.cssText = 'margin:0;padding:0 16px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap'; });
  expect(await measure(page)).toEqual([]);
});

for (const width of [1280, 900]) {
  test(`no page has content against a card or dialog edge at ${width} px`, async ({ page }) => {
    test.setTimeout(300_000);
    await page.setViewportSize({ width, height: 900 });
    await connect(page);
    const problems: string[] = [];
    for (const def of PAGES) {
      await page.goto(`/#${def.path}`);
      await page.waitForLoadState('networkidle').catch(() => undefined);
      // Let lists and charts lay out.
      await page.waitForTimeout(600);
      const found = await measure(page);
      if (found.length > 0) problems.push(`#${def.path}\n${lines(found)}`);
    }
    expect(problems, problems.join('\n\n')).toEqual([]);
  });
}
